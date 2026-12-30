use crate::protocol::{Failure, Format, Mode, Request, Result, Source};
use document_core::{ChangeSet, Command, Document};
use document_io::{Target, open, template};
use serde_json::{Value, json};
use storage::{Manifest, Status, Writer, digest};

pub(crate) fn completed(m: &Manifest) -> Value {
    let mut reply = json!({"ok":true,"state":"completed","doc_id":m.doc_id,"revision":m.revision,"etag":m.etag,"files":m.files,"missing":m.missing});
    if m.files.contains_key("docx") {
        reply["template"] = json!(m.template);
    }
    if let Some(backup) = &m.backup {
        reply["backup"] = json!(backup)
    }
    reply
}
fn validate(req: &Request) -> Result<()> {
    let output = &req.output;
    match (
        &output.mode,
        &req.source,
        output.dir.as_deref(),
        output.formats.as_slice(),
    ) {
        (Mode::Draft, _, Some(_), [Format::Md]) => Ok(()),
        (Mode::Release, _, Some(_), [Format::Md, Format::Docx] | [Format::Docx, Format::Md]) => {
            Ok(())
        }
        (Mode::Update, Source::File { file, .. }, None, [Format::Md])
            if file.starts_with("docs/") =>
        {
            Ok(())
        }
        _ => Err(Failure::invalid(
            "Для release задайте dir в out/ и formats [md, docx], для draft — [md]. Для update укажите исходник docs/ с if_match без dir",
        )),
    }
}

pub fn process(req: Request, query: bool, dry: bool) -> Result<Value> {
    let fingerprint = digest(&serde_json::to_vec(&req).expect("serializable request"));
    let id = &req.request_id;
    validate(&req)?;
    // Read before comparing if_match. A retry of an update sees the already changed source.
    let writer = if query || dry {
        None
    } else {
        Some(Writer::acquire()?)
    };
    if !dry {
        let state = storage::status(id, &fingerprint)?;
        match state {
            Status::Completed(m) => return Ok(completed(&m)),
            Status::Failed if query => {
                return Err(Failure::new(
                    5,
                    "PREVIOUS_FAILURE",
                    "Запись не завершена",
                    "Устраните причину и повторите задание",
                ));
            }
            _ if query => {
                return Ok(
                    json!({"ok":true,"state":if state==Status::Pending{"pending"}else{"unknown"}}),
                );
            }
            _ => {}
        }
    }
    let profile = template()?;
    let (doc, input) = load(req.source, &profile)?;
    let (doc, changes) = apply(doc, req.ops)?;
    let target = match req.output.mode {
        Mode::Update => Target::Update,
        Mode::Draft => Target::Draft(req.output.dir.as_deref().ok_or(storage::Error::Path)?),
        Mode::Release => Target::Release(req.output.dir.as_deref().ok_or(storage::Error::Path)?),
    };
    let prepared = document_io::prepare(id, fingerprint, &doc, input.as_ref(), &profile, target)?;
    let manifest = &prepared.manifest;
    if dry {
        return Ok(
            json!({"ok":true,"state":"dry_run","missing":manifest.missing,"changes":changes,"files":manifest.files,"etag":manifest.etag}),
        );
    }
    prepared.publish(&writer.expect("write mode"))?;
    Ok(completed(manifest))
}

pub(crate) fn load(
    source: Source,
    profile: &document_io::templates::Catalog,
) -> Result<(Document, Option<storage::Artifact>)> {
    Ok(match source {
        Source::New { new } => (
            Document::new(&new.doc_type, &new.doc_id).map_err(Failure::domain)?,
            None,
        ),
        Source::File { file, if_match } => {
            let (doc, tag, artifact) = open(&file, profile)?;
            if tag != if_match {
                return Err(storage::Error::Conflict.into());
            }
            (doc, Some(artifact))
        }
    })
}

pub(crate) fn apply(doc: Document, ops: Vec<Command>) -> Result<(Document, Vec<ChangeSet>)> {
    editor::batch(doc, ops).map_err(|rejected| {
        let mut failure = Failure::domain(rejected.error);
        failure.problem.op_index = Some(rejected.index);
        failure.problem.field = Some(rejected.field);
        failure
    })
}
