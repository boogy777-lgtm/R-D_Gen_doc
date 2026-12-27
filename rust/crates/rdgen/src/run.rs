use crate::protocol::{Failure, Format, Mode, Request, Result, Source};
use crate::{Codec, Document, Editor, etag, open, template};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use storage::{Artifact, Manifest, Publication, Status, Writer, digest};

fn completed(m: &Manifest) -> Value {
    let mut reply = json!({"ok":true,"state":"completed","doc_id":m.doc_id,"revision":m.revision,"etag":m.etag,"files":m.files,"missing":m.missing});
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
        (Mode::Update, Source::File { file, .. }, None, [Format::Md])
            if file.starts_with("docs/") =>
        {
            Ok(())
        }
        _ => Err(Failure::invalid(
            "Для draft задайте dir в out/ и formats [md]. Для update укажите исходник docs/ с if_match без dir",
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
    let (doc, input) = match req.source {
        Source::New { new } => (
            Document::new(&new.doc_type, &new.doc_id).map_err(Failure::domain)?,
            None,
        ),
        Source::File { file, if_match } => {
            let (doc, tag, artifact) = open(&file, &profile)?;
            if tag != if_match {
                return Err(storage::Error::Conflict.into());
            }
            (doc, Some(artifact))
        }
    };
    let (doc, changes) = editor::batch(doc, req.ops).map_err(|rejected| {
        let mut failure = Failure::domain(rejected.error);
        failure.problem.op_index = Some(rejected.index);
        failure.problem.field = Some(rejected.field);
        failure
    })?;
    if !storage::safe_name(doc.doc_id()) {
        return Err(storage::Error::Path.into());
    }
    let missing = doc.missing();
    let editor = Editor::new(Codec);
    let text = editor.preview(&doc).map_err(Failure::codec)?;
    let (path, backup) = if let Some(dir) = &req.output.dir {
        storage::output(dir)?;
        if input.is_none()
            && storage::checked(&format!("docs/{}.md", doc.doc_id()))?
                .try_exists()
                .map_err(storage::Error::from)?
        {
            return Err(storage::Error::Conflict.into());
        }
        (format!("{dir}/{}.md", doc.doc_id()), None)
    } else {
        let source = input
            .as_ref()
            .ok_or_else(|| Failure::invalid("Требуется файл"))?;
        (
            source.path.clone(),
            Some(Artifact {
                path: storage::backup_path(id),
                sha256: source.sha256.clone(),
            }),
        )
    };
    storage::checked(&path)?;
    if let Some(dir) = &req.output.dir {
        storage::checked(&format!("{dir}/manifest.json"))?;
    }
    if text.len() > 8 * 1024 * 1024 {
        return Err(storage::Error::Limit.into());
    }
    let files = BTreeMap::from([("md".into(), Artifact::new(path, text.as_bytes()))]);
    let manifest = Manifest {
        request_id: req.request_id,
        fingerprint,
        doc_id: doc.doc_id().into(),
        revision: doc.revision().into(),
        etag: etag(text.as_bytes(), &profile),
        template_sha256: digest(profile.as_bytes()),
        missing: missing.iter().copied().map(String::from).collect(),
        files,
        backup,
    };
    if dry {
        return Ok(
            json!({"ok":true,"state":"dry_run","missing":missing,"changes":changes,"files":manifest.files,"etag":manifest.etag}),
        );
    }
    let job = Publication {
        manifest: &manifest,
        md: text.as_bytes(),
        docx: None,
        input: input.as_ref(),
    };
    writer.expect("write mode").publish(job, || {
        if template().map_err(|_| storage::Error::Conflict)? != profile {
            return Err(storage::Error::Conflict);
        }
        Ok(())
    })?;
    Ok(completed(&manifest))
}
