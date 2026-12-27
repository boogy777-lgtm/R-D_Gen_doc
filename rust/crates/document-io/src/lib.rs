//! Both clients prepare the same versioned Markdown and Word publication.
//! Transport errors and UI decisions stay outside this crate.
pub mod workspace;
use document_core::{Document, catalog};
use editor::{Editor, MarkdownCodec};
use std::collections::BTreeMap;
use storage::{Artifact, Manifest, Publication, Writer, digest};

const MAX_REQUEST: u64 = 1024 * 1024;
const TEMPLATE: &str = "docs/_шаблоны/T_Стандарт.md";
const TEST_TEMPLATE: &str = include_str!("../../../../Migration/fixtures/T_Стандарт.md");

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Storage(#[from] storage::Error),
    #[error("{0}")]
    Codec(String),
    #[error("Не удалось создать Word. {0}")]
    Word(String),
    #[error("Экспорт Word проверяется только для ST")]
    Unsupported,
    #[error("Заполните обязательные поля. {}", .0.join(", "))]
    Missing(Vec<&'static str>),
}
pub type Result<T> = std::result::Result<T, Error>;

struct Codec;
impl MarkdownCodec for Codec {
    fn decode(&self, source: &str) -> std::result::Result<Document, String> {
        markdown::decode(source).map_err(|e| e.to_string())
    }
    fn encode(&self, doc: &Document) -> std::result::Result<String, String> {
        markdown::encode(doc).map_err(|e| e.to_string())
    }
}

pub fn template() -> Result<String> {
    if storage::checked(TEMPLATE)?
        .try_exists()
        .map_err(storage::Error::from)?
    {
        String::from_utf8(storage::read(TEMPLATE, MAX_REQUEST)?)
            .map_err(|_| Error::Codec("Требуется шаблон UTF-8".into()))
    } else {
        Ok(TEST_TEMPLATE.into())
    }
}

fn etag(data: &[u8], template: &str) -> String {
    let fields = serde_json::to_vec(catalog()).expect("field catalogue");
    let key = format!(
        "rdgen-md-v1:{}:{}:{}",
        storage::digest(&fields),
        storage::digest(template.as_bytes()),
        storage::digest(data)
    );
    storage::digest(key.as_bytes())
}

pub fn open(input: &str, template: &str) -> Result<(Document, String, storage::Artifact)> {
    let bytes = storage::source(input)?;
    let source = std::str::from_utf8(&bytes).map_err(|_| Error::Codec("Ожидается UTF-8".into()))?;
    let doc = Editor::new(Codec).open(source).map_err(Error::Codec)?;
    Ok((
        doc,
        etag(&bytes, template),
        storage::Artifact::new(input.into(), &bytes),
    ))
}

pub fn preview(doc: &Document) -> Result<String> {
    let text = Editor::new(Codec).preview(doc).map_err(Error::Codec)?;
    if text.len() > 8 * 1024 * 1024 {
        return Err(storage::Error::Limit.into());
    }
    Ok(text)
}

fn release_missing(doc: &Document, profile: &word::StExporter) -> Vec<&'static str> {
    let mut missing = doc.missing();
    if profile.has_approval(doc) {
        for field in document_core::catalog()
            .iter()
            .filter(|f| matches!(f.key, "meta.approver" | "meta.protocol"))
        {
            let value = doc.meta(field.key.trim_start_matches("meta.")).trim();
            if (value.is_empty() || value == field.placeholder || matches!(value, "XX" | "ХХ"))
                && !missing.contains(&field.key)
            {
                missing.push(field.key);
            }
        }
    }

    missing
}

fn validate(doc: &Document) -> Result<Vec<&'static str>> {
    Ok(release_missing(
        doc,
        &word::StExporter::new(&template()?).map_err(Error::Word)?,
    ))
}

pub enum Target<'a> {
    Draft(&'a str),
    Release(&'a str),
    Update,
}

pub struct Prepared<'a> {
    pub manifest: Manifest,
    text: String,
    binary: Option<Vec<u8>>,
    input: Option<&'a Artifact>,
    profile: &'a str,
}

impl Prepared<'_> {
    pub fn publish(&self, writer: &Writer) -> Result<()> {
        let job = Publication {
            manifest: &self.manifest,
            md: self.text.as_bytes(),
            docx: self.binary.as_deref(),
            input: self.input,
        };
        writer.publish(job, || {
            if template().map_err(|_| storage::Error::Conflict)? != self.profile {
                return Err(storage::Error::Conflict);
            }
            Ok(())
        })?;
        Ok(())
    }
}

pub fn prepare<'a>(
    id: &str,
    fingerprint: String,
    doc: &Document,
    input: Option<&'a Artifact>,
    profile: &'a str,
    target: Target<'_>,
) -> Result<Prepared<'a>> {
    if !storage::safe_name(doc.doc_id()) {
        return Err(storage::Error::Path.into());
    }
    let mut missing = doc.missing();
    let release = matches!(target, Target::Release(_));
    let dir = match target {
        Target::Draft(dir) | Target::Release(dir) => Some(dir),
        Target::Update => None,
    };
    let exporter = if release {
        if doc.doc_type() != "ST" {
            return Err(Error::Unsupported);
        }
        let profile = word::StExporter::new(profile).map_err(Error::Word)?;
        missing = release_missing(doc, &profile);
        if !missing.is_empty() {
            return Err(Error::Missing(missing));
        }
        Some(profile)
    } else {
        None
    };
    let editor = Editor::new(Codec);
    let text = preview(doc)?;
    let (path, backup) = if let Some(dir) = dir {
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
        let source = input.as_ref().ok_or(storage::Error::Path)?;
        (
            source.path.clone(),
            Some(Artifact {
                path: storage::backup_path(id),
                sha256: source.sha256.clone(),
            }),
        )
    };
    storage::checked(&path)?;
    if let Some(dir) = dir {
        storage::checked(&format!("{dir}/manifest.json"))?;
    }
    let mut files = BTreeMap::from([("md".into(), Artifact::new(path, text.as_bytes()))]);
    let binary = if let Some(exporter) = exporter {
        let path = format!("{}/{}.docx", dir.ok_or(storage::Error::Path)?, doc.doc_id());
        storage::checked(&path)?;
        let bytes = editor.export_form(doc, &exporter).map_err(Error::Word)?;
        if bytes.len() > 64 * 1024 * 1024 {
            return Err(storage::Error::Limit.into());
        }
        files.insert("docx".into(), Artifact::new(path, &bytes));
        Some(bytes)
    } else {
        None
    };
    let manifest = Manifest {
        template: if profile == TEST_TEMPLATE {
            "synthetic"
        } else {
            TEMPLATE
        }
        .into(),
        request_id: id.to_owned(),
        fingerprint,
        doc_id: doc.doc_id().into(),
        revision: doc.revision().into(),
        etag: etag(text.as_bytes(), profile),
        template_sha256: digest(profile.as_bytes()),
        missing: missing.iter().copied().map(String::from).collect(),
        files,
        backup,
    };

    Ok(Prepared {
        manifest,
        text,
        binary,
        input,
        profile,
    })
}
