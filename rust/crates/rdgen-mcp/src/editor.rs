use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use uuid::Uuid;

type Reply = Result<Value, Value>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    document: String,
    section: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct View {
    session: String,
    section: Option<String>,
    cursor: Option<usize>,
    limit: Option<usize>,
}

struct Session {
    handle: String,
    document: String,
    etag: Value,
    created: Instant,
}
#[derive(Default)]
pub struct Editor {
    sessions: VecDeque<Session>,
}

fn invalid() -> Value {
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
fn failure(e: rdgen::Failure) -> Value {
    json!({"code":e.problem.code,"message":e.problem.message,"action":e.problem.action,"missing":e.missing})
}
fn path(document: &str) -> Result<String, Value> {
    if !storage::safe_name(document) || document.starts_with('_') || document.len() > 160 {
        return Err(invalid());
    }
    Ok(format!("docs/{document}.md"))
}
impl Editor {
    pub fn call(&mut self, name: &str, args: Value) -> Reply {
        self.sessions
            .retain(|s| s.created.elapsed() < Duration::from_secs(3600));
        match name {
            "rdgen_open" | "rdgen_inspect" => {
                let Open { document, section } = parse(args)?;
                let inspect = name == "rdgen_inspect";
                let target = node(section.as_deref())?;
                let record = rdgen::inspect(
                    &path(&document)?,
                    vec!["missing".into()],
                    if inspect { target } else { None },
                    1,
                    0,
                )
                .map_err(failure)?;
                if inspect {
                    return Ok(record);
                }
                let handle = Uuid::new_v4().simple().to_string();
                let result = json!({"session":handle,"document":document,"section":section,"revision":record["revision"],"etag":record["etag"],"missing":record["missing"]});
                if self.sessions.len() >= 32 {
                    self.sessions.pop_front();
                }
                self.sessions.push_back(Session {
                    handle,
                    document,
                    etag: record["etag"].clone(),
                    created: Instant::now(),
                });
                Ok(result)
            }
            "rdgen_view" => {
                let view: View = parse(args)?;
                let session = self
                    .sessions
                    .iter()
                    .find(|s| s.handle == view.session)
                    .ok_or_else(
                        || json!({"code":"EXPIRED","message":"Откройте документ заново"}),
                    )?;
                let result = rdgen::inspect(
                    &path(&session.document)?,
                    vec![
                        "meta.title".into(),
                        "missing".into(),
                        "body.sections".into(),
                    ],
                    node(view.section.as_deref())?,
                    view.limit.unwrap_or(50),
                    view.cursor.unwrap_or(0),
                )
                .map_err(failure)?;
                if result["etag"] != session.etag {
                    return Err(
                        json!({"code":"CONFLICT","message":"Файл изменился. Откройте свежую версию для сравнения."}),
                    );
                }
                Ok(result)
            }
            _ => Err(invalid()),
        }
    }
}
