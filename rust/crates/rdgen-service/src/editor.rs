use crate::approval::{Jobs, Request};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use uuid::Uuid;

pub type Reply = Result<Value, Value>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    document: String,
    extension: Option<String>,
    section: Option<String>,
    r#type: Option<String>,
    template: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct View {
    session: String,
    section: Option<String>,
    cursor: Option<usize>,
    limit: Option<usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Documents {
    search: Option<String>,
    cursor: Option<usize>,
    limit: Option<usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Status {
    document: String,
    request_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Propose {
    session: String,
    changes: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Preview {
    session: String,
    changes: Value,
    mode: String,
    offset: Option<usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submit {
    session: String,
    changes: Value,
    mode: String,
    request_id: String,
}

struct Session {
    handle: String,
    source: Value,
    doc_id: String,
    created: Instant,
    proposals: Value,
    preview: Option<(String, Value)>,
}
#[derive(Default)]
pub struct Editor {
    sessions: VecDeque<Session>,
    jobs: Jobs,
}

pub fn invalid() -> Value {
    json!({"code":"INVALID_INPUT","message":"Проверьте шифр, номер раздела и параметры запроса"})
}
fn parse<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, Value> {
    serde_json::from_value(v).map_err(|_| invalid())
}
fn node(section: Option<&str>) -> Result<Option<String>, Value> {
    section
        .map(|s| {
            let n = s.strip_prefix('s').unwrap_or(s);
            if n.len() > 40
                || !n
                    .split('.')
                    .all(|part| part.parse::<u32>().is_ok_and(|v| v > 0))
            {
                return Err(invalid());
            }
            Ok(format!("s{n}"))
        })
        .transpose()
}
pub fn failure(e: rdgen_engine::Failure) -> Value {
    json!({"code":e.problem.code,"message":e.problem.message,"action":e.problem.action,"missing":e.missing})
}
fn path(document: &str, extension: &str) -> Result<String, Value> {
    if !extension.eq_ignore_ascii_case("md")
        || !storage::safe_name(document)
        || document.starts_with('_')
        || document.len() > 160
    {
        return Err(invalid());
    }
    Ok(format!("docs/{document}.{extension}"))
}
fn validate(changes: &Value) -> Result<(), Value> {
    let rows = changes.as_array().ok_or_else(invalid)?;
    if rows.len() > 128 || changes.to_string().len() > 128 * 1024 {
        return Err(invalid());
    }
    let mut ids = std::collections::BTreeSet::new();
    for change in rows {
        let id = change["id"].as_str().ok_or_else(invalid)?;
        let value = &change["value"];
        if !ids.insert(id)
            || !(value.is_string()
                || value.is_boolean()
                || (id == "revision.append" && value.is_object()))
        {
            return Err(invalid());
        }
    }
    Ok(())
}
impl Session {
    fn request(&self, changes: Value, mode: String) -> Result<Request, Value> {
        validate(&changes)?;
        let key = serde_json::to_vec(&("rdgen-mcp-v1", &self.source, &mode, &changes))
            .map_err(|_| invalid())?;
        let id = format!("mcp-{}", storage::digest(&key));
        Ok(Request {
            id,
            source: self.source.clone(),
            changes,
            mode,
            doc_id: self.doc_id.clone(),
        })
    }
}
impl Editor {
    fn session(&mut self, handle: &str) -> Result<&mut Session, Value> {
        self.sessions
            .iter_mut()
            .find(|s| s.handle == handle)
            .ok_or_else(|| json!({"code":"EXPIRED","message":"Откройте документ заново"}))
    }
    fn open(&mut self, args: Open, inspect: bool) -> Reply {
        let Open {
            document,
            extension,
            section,
            r#type,
            template,
        } = args;
        let ext = extension.as_deref().unwrap_or("md");
        let file = path(&document, ext)?;
        let target = node(section.as_deref())?;
        let (mut source, record) = if let Some(kind) = r#type {
            if inspect || ext != "md" || storage::checked(&file).map_err(|_| invalid())?.exists() {
                return Err(invalid());
            }
            let new = json!({"new":{"doc_id":document,"type":kind}});
            let card = rdgen_engine::card(&new, &json!([]), None, 1, 0).map_err(failure)?;
            if template.is_some_and(|t| t != card["template"]) {
                return Err(
                    json!({"code":"CONFLICT","message":"Профиль изменился. Обновите список шаблонов."}),
                );
            }
            (new, card)
        } else {
            if template.is_some() {
                return Err(invalid());
            }
            let record = rdgen_engine::inspect(
                &file,
                vec!["missing".into()],
                if inspect { target } else { None },
                1,
                0,
            )
            .map_err(failure)?;
            if inspect {
                if record.to_string().len() > 16 * 1024 {
                    return Err(
                        json!({"code":"LIMIT","message":"Длинный раздел доступен в карточке"}),
                    );
                }
                return Ok(record);
            }
            (json!({"file":file}), record)
        };
        source["if_match"] = record["etag"].clone();
        let doc_id = record["doc_id"].as_str().ok_or_else(invalid)?.to_owned();
        let handle = Uuid::new_v4().simple().to_string();
        let mut result = json!({"session":handle,"is_new":source.get("new").is_some(),"document":document,"doc_id":doc_id,"section":section,"revision":record["revision"],"etag":record["etag"],"missing":record["missing"]});
        if ext != "md" {
            result["extension"] = json!(ext);
        }
        if self.sessions.len() >= 32 {
            self.sessions.pop_front();
        }
        self.sessions.push_back(Session {
            handle,
            doc_id,
            source,
            created: Instant::now(),
            proposals: json!([]),
            preview: None,
        });
        Ok(result)
    }
    pub fn call(&mut self, name: &str, args: Value) -> Reply {
        self.sessions
            .retain(|s| s.created.elapsed() < Duration::from_secs(3600));
        match name {
            "rdgen_open" | "rdgen_inspect" => self.open(parse(args)?, name == "rdgen_inspect"),
            "rdgen_documents" => {
                let d: Documents = parse(args)?;
                rdgen_engine::documents(
                    d.search.as_deref().unwrap_or_default(),
                    d.limit.unwrap_or(25),
                    d.cursor.unwrap_or(0),
                )
                .map_err(failure)
            }
            "rdgen_view" => {
                let view: View = parse(args)?;
                let s = self.session(&view.session)?;
                let mut result = rdgen_engine::card(
                    &s.source,
                    &json!([]),
                    node(view.section.as_deref())?,
                    view.limit.unwrap_or(50),
                    view.cursor.unwrap_or(0),
                )
                .map_err(failure)?;
                result["proposals"] = s.proposals.clone();
                Ok(result)
            }
            "rdgen_propose" => {
                let Propose { session, changes } = parse(args)?;
                let s = self.session(&session)?;
                let job = s.request(changes, "save".into())?;
                let diff = rdgen_engine::diff(&job.source, &job.changes).map_err(failure)?;
                let preview = job.preview(0)?;
                s.proposals = job.changes;
                Ok(
                    json!({"session":session,"proposed":diff.as_array().map_or(0,Vec::len),"md_sha256":preview["files"]["md"]["sha256"]}),
                )
            }
            "rdgen_preview" => {
                let Preview {
                    session,
                    changes,
                    mode,
                    offset,
                } = parse(args)?;
                let s = self.session(&session)?;
                let job = s.request(changes, mode)?;
                let offset = offset.unwrap_or(0);
                let result = job.preview(offset)?;
                if offset == 0 && result["state"] == "dry_run" {
                    s.preview = Some((job.id, result["files"].clone()));
                }
                Ok(result)
            }
            "rdgen_submit" => {
                let Submit {
                    session,
                    changes,
                    mode,
                    request_id,
                } = parse(args)?;
                let s = self.session(&session)?;
                let job = s.request(changes, mode)?;
                if job.id != request_id {
                    return Err(invalid());
                }
                let files=s.preview.as_ref().filter(|(id,_)|*id==request_id).map(|(_,f)|f.clone()).ok_or_else(||json!({"code":"PREVIEW_REQUIRED","message":"Повторите предпросмотр перед записью"}))?;
                self.jobs.start(job, files)
            }
            "rdgen_status" => {
                let status: Status = parse(args)?;
                self.jobs
                    .status(&status.document, status.request_id.as_deref())
            }
            _ => Err(invalid()),
        }
    }
}
