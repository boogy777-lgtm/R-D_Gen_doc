//! Both clients prepare the same versioned Markdown and Word publication.
//! Transport errors and UI decisions stay outside this crate.
pub mod settings;
pub mod workspace;
use document_core::{Document, catalog};
use editor::{Editor, MarkdownCodec};
use std::collections::BTreeMap;
use storage::{Artifact, Manifest, Publication, Writer};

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
    fn checked_encode(&self, doc: &Document) -> std::result::Result<String, String> {
        // markdown::encode already decodes every generated document. Only
        // verbatim imports take the short path and require a check here.
        let text = self.encode(doc)?;
        if doc.original().is_some() && self.decode(&text)? != *doc {
            return Err("Повторное чтение Markdown изменило модель документа".into());
        }
        Ok(text)
    }
}

pub mod templates;
use templates::Catalog;
pub use templates::load as template;

pub fn etag(data: &[u8], template: &Catalog) -> String {
    etag_from_hash(&storage::digest(data), template)
}

fn etag_from_hash(content: &str, template: &Catalog) -> String {
    // The field catalogue is compiled into the binary. The template is live.
    static FIELDS: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        storage::digest(&serde_json::to_vec(catalog()).expect("field catalogue"))
    });
    let key = format!("rdgen-md-v1:{}:{}:{content}", *FIELDS, template.digest);
    storage::digest(key.as_bytes())
}

pub fn open(input: &str, template: &Catalog) -> Result<(Document, String, storage::Artifact)> {
    let bytes = storage::source(input)?;
    let source = std::str::from_utf8(&bytes).map_err(|_| Error::Codec("Ожидается UTF-8".into()))?;
    let doc = Editor::new(Codec).open(source).map_err(Error::Codec)?;
    let file = Artifact::new(input.into(), &bytes);
    Ok((doc, etag_from_hash(&file.sha256, template), file))
}

pub fn preview(doc: &Document) -> Result<String> {
    checked_text(Editor::new(Codec).preview(doc).map_err(Error::Codec)?)
}

fn checked_text(text: String) -> Result<String> {
    if text.len() > 8 * 1024 * 1024 {
        return Err(storage::Error::Limit.into());
    }
    Ok(text)
}

fn release_missing(doc: &Document, profile: &word::DocxExporter) -> Vec<&'static str> {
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
    Ok(release_missing(doc, &template()?.exporter(doc)?.0))
}

pub enum Target<'a> {
    Draft(&'a str),
    Release(&'a str),
    /// Word from the editor can be reviewed before all required fields are filled.
    FormWord,
    Update,
    /// First native save for a new form. Never replace an existing document.
    Create,
}

pub struct Prepared<'a> {
    pub manifest: Manifest,
    text: String,
    binary: Option<Vec<u8>>,
    images: BTreeMap<String, Artifact>,
    input: Option<&'a Artifact>,
    profile: &'a Catalog,
}

impl Prepared<'_> {
    pub fn markdown(&self) -> &str {
        &self.text
    }

    pub fn publish(&self, writer: &Writer) -> Result<()> {
        let job = Publication {
            manifest: &self.manifest,
            md: self.text.as_bytes(),
            docx: self.binary.as_deref(),
            images: &self.images,
            input: self.input,
        };
        writer.publish(job, || {
            if &template().map_err(|_| storage::Error::Conflict)? != self.profile {
                return Err(storage::Error::Conflict);
            }
            Ok(())
        })?;
        Ok(())
    }
}

fn image_path(url: &str) -> std::result::Result<String, String> {
    let invalid = "Укажите относительный путь к PNG или JPEG рядом с документом, без переходов .. и внешних адресов.";
    let relative = percent_encoding::percent_decode_str(url)
        .decode_utf8()
        .map_err(|_| invalid)?;
    let relative = relative.strip_prefix("./").unwrap_or(&relative);
    let extension = relative
        .rsplit_once('.')
        .ok_or(invalid)?
        .1
        .to_ascii_lowercase();
    if !matches!(extension.as_str(), "png" | "jpg" | "jpeg")
        || !relative.split('/').all(storage::safe_name)
    {
        return Err(invalid.into());
    }
    Ok(relative.to_owned())
}

/// Only workspace-local, relative links. Resolve relative to the Markdown
/// source so an exported package can be moved and re-opened independently.
fn load_image(
    url: &str,
    input: Option<&Artifact>,
    images: &mut BTreeMap<String, Artifact>,
) -> std::result::Result<Vec<u8>, String> {
    let relative = image_path(url)?;
    let base = input
        .and_then(|i| i.path.rsplit_once('/'))
        .map_or("docs", |(directory, _)| directory);
    let path = format!("{base}/{relative}");
    let bytes = storage::read(&path, storage::MAX_IMAGE)
        .map_err(|_| format!("Проверьте наличие файла {relative} и размер до 8 МиБ."))?;
    if !word::is_raster(&bytes) {
        return Err("Проверьте содержимое PNG или JPEG.".into());
    }
    let artifact = Artifact::new(path, &bytes);
    if images
        .get(&relative)
        .is_some_and(|previous| previous != &artifact)
    {
        return Err("Изображение изменилось. Повторите выпуск.".into());
    }
    images.insert(relative, artifact);
    Ok(bytes)
}

pub fn prepare<'a>(
    id: &str,
    fingerprint: String,
    doc: &Document,
    input: Option<&'a Artifact>,
    profile: &'a Catalog,
    target: Target<'_>,
) -> Result<Prepared<'a>> {
    if !storage::safe_name(doc.doc_id()) {
        return Err(storage::Error::Path.into());
    }
    let draft = matches!(target, Target::Draft(_));
    let (mut exporter, label, missing) = if matches!(target, Target::Release(_) | Target::FormWord)
    {
        let (exporter, name) = profile.exporter(doc)?;
        let missing = release_missing(doc, &exporter);
        if !missing.is_empty() && matches!(target, Target::Release(_)) {
            return Err(Error::Missing(missing));
        }
        (Some(exporter), name, missing)
    } else {
        (None, "draft".into(), doc.missing())
    };
    let form_dir;
    let dir = match target {
        Target::Draft(dir) | Target::Release(dir) => Some(dir),
        Target::FormWord => {
            form_dir = if missing.is_empty() {
                format!("out/{id}")
            } else {
                format!("out/draft-{id}")
            };
            Some(form_dir.as_str())
        }
        Target::Update | Target::Create => None,
    };
    let text = if exporter.is_some() {
        checked_text(markdown::encode_for_word(doc).map_err(|e| Error::Codec(e.to_string()))?)?
    } else {
        preview(doc)?
    };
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
    } else if matches!(target, Target::Create) {
        let path = format!("docs/{}.md", doc.doc_id());
        if input.is_some()
            || storage::checked(&path)?
                .try_exists()
                .map_err(storage::Error::from)?
        {
            return Err(storage::Error::Conflict.into());
        }
        (path, None)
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
    let md = Artifact::new(path, text.as_bytes());
    let etag = etag_from_hash(&md.sha256, profile);
    let mut files = BTreeMap::from([("md".into(), md)]);
    let mut images = BTreeMap::new();
    if draft {
        // Preserve unresolved links during editing. Only release treats an
        // incomplete image as a blocking error. Bound reads even for repeats.
        let mut remaining = 32_usize * 1024 * 1024;
        let mut visited = std::collections::BTreeSet::new();
        word::visit_images(&text, |url| {
            if visited.len() < 128
                && remaining > 0
                && visited.insert(url.to_owned())
                && let Ok(bytes) = load_image(url, input, &mut images)
            {
                remaining = remaining.saturating_sub(bytes.len());
            }
            Ok(())
        })
        .map_err(Error::Word)?;
    }
    let binary = if let Some(exporter) = &mut exporter {
        let path = format!("{}/{}.docx", dir.ok_or(storage::Error::Path)?, doc.doc_id());
        storage::checked(&path)?;
        exporter
            .load_images(&text, |url| load_image(url, input, &mut images))
            .map_err(Error::Word)?;
        let bytes = exporter.export_markdown(doc, &text).map_err(Error::Word)?;
        if bytes.len() > 64 * 1024 * 1024 {
            return Err(storage::Error::Limit.into());
        }
        files.insert("docx".into(), Artifact::new(path, &bytes));
        Some(bytes)
    } else {
        None
    };
    let manifest = Manifest {
        template: label,
        request_id: id.to_owned(),
        fingerprint,
        doc_id: doc.doc_id().into(),
        revision: doc.revision().into(),
        etag,
        template_sha256: profile.digest.clone(),
        missing: missing.iter().copied().map(String::from).collect(),
        files,
        images: images
            .iter()
            .map(|(relative, source)| {
                let path = format!("{}/{relative}", dir.unwrap_or_default());
                storage::checked(&path)?;
                Ok(Artifact {
                    path,
                    sha256: source.sha256.clone(),
                })
            })
            .collect::<Result<_>>()?,
        backup,
    };

    Ok(Prepared {
        manifest,
        text,
        binary,
        images,
        input,
        profile,
    })
}
