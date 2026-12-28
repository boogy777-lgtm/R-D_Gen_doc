//! Interactive, bounded views of the same workspace as CLI v1 and Rune.
//! The caller owns authorization. A card cannot choose a publication path,
//! pass arbitrary CLI arguments, or change the identifier of an open file.
use crate::protocol::{NewDocument, Source};
use crate::{Failure, MAX_REQUEST, Result, bounded, describe, field_schema, page, run};
use document_core::{ChangeSet, Command, Document, FieldKind, TYPES, catalog};
use document_io::{
    Target, template,
    templates::Catalog,
    workspace::{self, Workspace},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use storage::{Artifact, Manifest, Status, Writer, digest, obsidian};

fn check_limit(limit: usize) -> Result<()> {
    if !(1..=200).contains(&limit) {
        return Err(Failure::invalid("Укажите размер страницы от 1 до 200."));
    }
    Ok(())
}

pub fn documents(search: &str, limit: usize, cursor: usize) -> Result<Value> {
    check_limit(limit)?;
    if search.len() > 512 {
        return Err(Failure::invalid("Сократите запрос поиска до 512 байт."));
    }
    let references = document_io::settings::load()
        .map_err(Failure::codec)?
        .references;
    let refs = if references == "docs/_справочники" {
        obsidian::inspect_with_defaults()?
    } else {
        obsidian::inspect_read_only(Path::new(&references))?
    };
    let files = Workspace::default().list().map_err(|error| {
        Failure::new(
            5,
            "STORAGE_ERROR",
            error,
            "Проверьте доступ к docs и размер хранилища.",
        )
    })?;
    let mut result = json!({"ok":true,"types":TYPES,"templates":document_io::templates::list()?,
        "catalogs":refs.catalogs});
    // JSON v1 rows omit the parent. Only the interactive department
    // picker needs the relationship used by the native editor.
    for (index, row) in refs.catalogs["departments"].iter().enumerate() {
        if let Some(parent) = &row.parent {
            result["catalogs"]["departments"][index]["parent"] = json!(parent);
        }
    }
    for &kind in TYPES {
        let doc = Document::new(kind, "new").map_err(Failure::domain)?;
        let department = obsidian::department_code(&refs.catalogs, doc.meta("department"));
        result["suggestions"][kind] =
            json!(workspace::suggestion(&doc, kind, department, &files, false));
    }
    let query = search.trim().to_lowercase();
    let rows = files
        .iter()
        .filter(|row| {
            query.is_empty()
                || [&row.id, &row.title, &row.department, &row.path, &row.status]
                    .iter()
                    .any(|field| field.to_lowercase().contains(&query))
        })
        .map(|row| {
            json!({"doc_id":row.id,"path":row.path,"type":row.doc_type,"title":row.title,
        "revision":row.revision,"department":row.department,"status":row.status,
        "updated":row.updated,"valid":row.sha256.is_some()})
        });
    page(&mut result, "documents", rows, limit, cursor);
    bounded(result)
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Input {
    File {
        file: String,
        if_match: String,
    },
    New {
        new: NewDocument,
        if_match: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    id: String,
    value: Value,
}

impl Edit {
    fn command(self) -> Result<Command> {
        let Self { id, value } = self;
        if id == "revision.append" {
            return Ok(Command::RevisionAppend {
                value: serde_json::from_value(value).map_err(Failure::invalid)?,
            });
        }
        if id.starts_with('s') {
            let value = if value.is_string() {
                json!({"body":value})
            } else {
                value
            };
            return Ok(Command::Edit { id, value });
        }
        Ok(Command::Set { field: id, value })
    }
}

struct Form {
    doc: Document,
    input: Option<Artifact>,
    tag: String,
    changes: Vec<ChangeSet>,
}

fn load(
    profile: &Catalog,
    source: &Value,
    changes: &Value,
    require_version: bool,
) -> Result<(Document, Option<Artifact>, String)> {
    if !source.is_object()
        || changes.as_array().is_none_or(|rows| rows.len() > 512)
        || source.to_string().len() + changes.to_string().len() > MAX_REQUEST as usize
    {
        return Err(Failure::invalid(
            "Проверьте источник и список правок. Пределы составляют 512 операций и 1 МиБ.",
        ));
    }
    let (source, expected) =
        match serde_json::from_value(source.clone()).map_err(Failure::invalid)? {
            Input::File { file, if_match } => {
                if !file.strip_prefix("docs/").is_some_and(storage::safe_name) {
                    return Err(storage::Error::Path.into());
                }
                (
                    Source::File {
                        file,
                        if_match: if_match.clone(),
                    },
                    Some(if_match),
                )
            }
            Input::New { new, if_match } => {
                if !storage::safe_name(&new.doc_id)
                    || !storage::safe_name(&format!("{}.docx", new.doc_id))
                {
                    return Err(storage::Error::Path.into());
                }
                if require_version && if_match.is_none() {
                    return Err(Failure::invalid(
                        "Получите etag новой формы перед сохранением.",
                    ));
                }
                let path = storage::checked(&format!("docs/{}.md", new.doc_id))?;
                if path.try_exists().map_err(storage::Error::from)? {
                    return Err(storage::Error::Conflict.into());
                }
                (Source::New { new }, if_match)
            }
        };
    let (doc, input) = run::load(source, profile)?;
    let tag = if input.is_some() {
        expected.ok_or(storage::Error::Conflict)?
    } else {
        // Bind a new form to the same template snapshot as an imported one.
        let tag = document_io::etag(document_io::preview(&doc)?.as_bytes(), profile);
        if expected.is_some_and(|s| s != tag) {
            return Err(storage::Error::Conflict.into());
        }
        tag
    };
    Ok((doc, input, tag))
}

fn form(profile: &Catalog, source: &Value, changes: &Value, require_version: bool) -> Result<Form> {
    let (doc, input, tag) = load(profile, source, changes, require_version)?;
    let (doc, changes) = apply(doc, changes)?;
    Ok(Form {
        doc,
        input,
        tag,
        changes,
    })
}

fn apply(doc: Document, changes: &Value) -> Result<(Document, Vec<ChangeSet>)> {
    let edits: Vec<Edit> = serde_json::from_value(changes.clone()).map_err(Failure::invalid)?;
    let commands = edits
        .into_iter()
        .map(Edit::command)
        .collect::<Result<_>>()?;
    run::apply(doc, commands)
}

/// Prepare a trusted confirmation from the actual source and validated final
/// model. Never take "before" text or field labels from an untrusted view.
pub fn diff(source: &Value, changes: &Value) -> Result<Value> {
    let (before, _, _) = load(&template()?, source, changes, true)?;
    let (after, _) = apply(before.clone(), changes)?;
    let mut seen = std::collections::BTreeSet::new();
    let mut rows = vec![];
    let mut budget = crate::MAX_RESPONSE;
    for edit in changes
        .as_array()
        .ok_or_else(|| Failure::invalid("Ожидается список правок."))?
    {
        let id = edit["id"]
            .as_str()
            .ok_or_else(|| Failure::invalid("Укажите id поля."))?;
        if !seen.insert(id) {
            continue;
        }
        let (old, new) = if id == "revision.append" {
            (
                json!(before.change_log().last()),
                json!(&after.change_log()[before.change_log().len()..]),
            )
        } else if id.starts_with('s') {
            let section = |doc: &Document| {
                crate::read_node(doc, id)
                    .ok_or_else(|| Failure::domain(document_core::DomainError::NotFound))
            };
            let (mut old, mut new) = (section(&before)?, section(&after)?);
            if old["title"] == new["title"] {
                (old["body"].take(), new["body"].take())
            } else {
                (old, new)
            }
        } else {
            (
                before.field(id).unwrap_or_default(),
                after.field(id).unwrap_or_default(),
            )
        };
        let row = json!({"id":id,"before":old,"after":new});
        budget = budget
            .checked_sub(row.to_string().len())
            .ok_or(storage::Error::Limit)?;
        rows.push(row);
    }
    bounded(Value::Array(rows))
}

/// The etag identifies the original snapshot, even after previewing changes.
/// Only scalar inputs and one page of section titles cross the UI boundary.
pub fn card(
    source: &Value,
    changes: &Value,
    node: Option<String>,
    limit: usize,
    cursor: usize,
) -> Result<Value> {
    check_limit(limit)?;
    let profile = template()?;
    let Form { doc, tag, .. } = form(&profile, source, changes, false)?;
    let mut select: Vec<String> = catalog()
        .iter()
        .filter(|f| matches!(f.kind, FieldKind::Text | FieldKind::Boolean))
        .map(|f| f.key.to_owned())
        .collect();
    select.extend(["body.sections", "missing", "last_revision"].map(String::from));
    let mut result = describe(&doc, &tag, select, node, limit, cursor)?;
    result["schema"] = json!(field_schema(&doc));
    result["template"] = json!(profile.name(doc.doc_type())?);
    bounded(result)
}

fn receipt(manifest: &Manifest) -> Result<Value> {
    let mut value = run::completed(manifest);
    value["request_id"] = json!(manifest.request_id);
    if let Some(file) = manifest.files.get("docx") {
        let (dir, _) = file.path.rsplit_once('/').ok_or(storage::Error::Damaged)?;
        value["manifest"] = json!(format!("{dir}/manifest.json"));
    }
    bounded(value)
}

fn check_id(id: &str) -> Result<()> {
    if id.trim().is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
        return Err(Failure::invalid("Укажите request_id длиной до 128 байт."));
    }
    Ok(())
}

pub fn status(doc_id: &str, request_id: Option<&str>) -> Result<Value> {
    if !storage::safe_name(doc_id) {
        return Err(storage::Error::Path.into());
    }
    if let Some(id) = request_id {
        check_id(id)?;
    }
    let Some((id, state)) = storage::document_status(doc_id, request_id)? else {
        return Ok(json!({"ok":true,"doc_id":doc_id,"state":"unknown"}));
    };
    let name = match state {
        Status::Completed(m) => return receipt(&m),
        Status::Failed => "failed",
        Status::Pending => "pending",
        Status::Unknown => "unknown",
    };
    Ok(json!({"ok":true,"state":name,"doc_id":doc_id,"request_id":id}))
}

/// The dry run uses the same encoder, validation, artifact digests and limits
/// as publication. Preview offsets are UTF-8 byte positions returned by us.
pub fn submit(
    source: &Value,
    changes: &Value,
    mode: &str,
    request_id: &str,
    dry: bool,
    offset: usize,
) -> Result<Value> {
    execute(source, changes, mode, request_id, dry, offset, None)
}

/// Commit only the files shown by the trusted preview. An attachment may
/// change while the confirmation dialog is open, without changing Markdown.
pub fn submit_confirmed(
    source: &Value,
    changes: &Value,
    mode: &str,
    request_id: &str,
    expected_files: &Value,
) -> Result<Value> {
    execute(
        source,
        changes,
        mode,
        request_id,
        false,
        0,
        Some(expected_files),
    )
}

fn execute(
    source: &Value,
    changes: &Value,
    mode: &str,
    request_id: &str,
    dry: bool,
    offset: usize,
    expected_files: Option<&Value>,
) -> Result<Value> {
    let checked_receipt = |manifest: &Manifest| -> Result<Value> {
        let reply = receipt(manifest)?;
        if expected_files.is_some_and(|expected| expected != &reply["files"]) {
            return Err(storage::Error::Conflict.into());
        }
        Ok(reply)
    };
    check_id(request_id)?;
    if !matches!(mode, "save" | "release") || (!dry && offset != 0) {
        return Err(Failure::invalid(
            "Укажите save или release. Смещение доступно только для просмотра.",
        ));
    }
    let fingerprint =
        digest(&serde_json::to_vec(&("card-v1", source, changes, mode)).map_err(Failure::invalid)?);
    let writer = if dry { None } else { Some(Writer::acquire()?) };
    // A replay of an update must work even though the input version changed.
    if let Status::Completed(m) = storage::status(request_id, &fingerprint)? {
        return checked_receipt(&m);
    }
    let profile = template()?;
    let Form {
        doc,
        input,
        tag,
        changes,
    } = form(&profile, source, changes, true)?;
    let release_dir = format!("out/rdgen-{tag}");
    let target = match mode {
        "release" if input.is_some() && changes.is_empty() => Target::Release(&release_dir),
        "release" => {
            return Err(Failure::invalid(
                "Сначала сохраните черновик. Для выпуска откройте сохранённую версию без новых правок.",
            ));
        }
        _ if input.is_some() => Target::Update,
        _ => Target::Create,
    };
    let prepared = document_io::prepare(
        request_id,
        fingerprint,
        &doc,
        input.as_ref(),
        &profile,
        target,
    )?;
    let mut reply = checked_receipt(&prepared.manifest)?;
    if let Some(writer) = writer {
        prepared.publish(&writer)?;
        return Ok(reply);
    }
    let markdown = prepared.markdown();
    if !markdown.is_char_boundary(offset) {
        return Err(Failure::invalid(
            "Используйте next_offset предыдущей страницы.",
        ));
    }
    let end = markdown.floor_char_boundary((offset + 12288).min(markdown.len()));
    reply["state"] = json!("dry_run");
    reply["changes"] = json!(changes);
    reply["markdown"] = json!(&markdown[offset..end]);
    if end < markdown.len() {
        reply["next_offset"] = json!(end);
    }
    bounded(reply)
}
