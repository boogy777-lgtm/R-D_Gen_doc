//! One immutable snapshot for 'inspect', GUI, validation and publication.
//! Only declarative T_*.md profiles are loaded. No template code runs.
use crate::{Error, Result, TEST_TEMPLATE};
use document_core::{Document, TYPES};
use std::collections::BTreeMap;
use std::path::Path;

const DEFAULT_ROOT: &str = "docs/_шаблоны";
const PRIMARY: &str = "T_Стандарт.md";

#[derive(Debug, Clone, serde::Serialize)]
pub struct TemplateInfo {
    pub doc_type: String,
    pub hms_level: i8,
    pub name: String,
    pub approver_role: String,
}

pub fn hms_level(kind: &str) -> i8 {
    match kind {
        "Code" => 0,
        "Policy" => 1,
        "BP" => 2,
        "ST" => 3,
        "PM" => 4,
        "WM" => 5,
        _ => -1,
    }
}

#[derive(Debug, PartialEq)]
struct Entry {
    name: String,
    source: String,
}
#[derive(Debug, PartialEq)]
pub struct Catalog {
    entries: Vec<Entry>,
    pub(crate) digest: String,
}

fn entry(path: &Path, root: &Path, name: String) -> Result<Entry> {
    let source = String::from_utf8(storage::external_read(path, crate::MAX_REQUEST)?)
        .map_err(|_| Error::Codec(format!("Проверьте кодировку UTF-8 в {name}.")))?;
    // A missing include must block Word but cannot prevent saving a draft.
    let resolved = word::resolve_template(&source, |token| {
        let shield = root.join("_shields").join(format!("Shield_{token}.md"));
        String::from_utf8(storage::external_read(&shield, 64 * 1024).map_err(|e| e.to_string())?)
            .map_err(|_| "Проверьте кодировку Shield.".to_string())
    });
    Ok(Entry {
        name,
        source: resolved.unwrap_or(source),
    })
}

pub fn load() -> Result<Catalog> {
    let settings = crate::settings::load().map_err(Error::Codec)?;
    load_from(&settings.factory)
}

pub(crate) fn validate_root(factory: &str) -> Result<()> {
    load_from(factory)?.definitions().map(|_| ())
}

fn load_from(factory: &str) -> Result<Catalog> {
    let root = Path::new(factory);
    let mut entries = Vec::new();
    if factory != DEFAULT_ROOT
        || storage::checked(DEFAULT_ROOT)?
            .try_exists()
            .map_err(storage::Error::from)?
    {
        storage::external_checked(root)?;
        for item in std::fs::read_dir(root).map_err(storage::Error::from)? {
            let item = item.map_err(storage::Error::from)?;
            let Some(name) = item
                .file_name()
                .to_str()
                .filter(|n| n.starts_with("T_") && storage::is_markdown(n))
                .map(String::from)
            else {
                continue;
            };
            if !storage::safe_name(&name) || entries.len() >= 32 {
                return Err(Error::Word(
                    "Проверьте имена и число файлов T_*.md (до 32).".into(),
                ));
            }
            entries.push(entry(&item.path(), root, name)?);
        }
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    // Preserve legacy etags for a single ST file and for the embedded test profile.
    let digest = match entries.as_slice() {
        [] if factory == DEFAULT_ROOT => storage::digest(TEST_TEMPLATE.as_bytes()),
        [e] if factory == DEFAULT_ROOT && e.name == PRIMARY => storage::digest(e.source.as_bytes()),
        _ => {
            let keys: Vec<_> = entries
                .iter()
                .map(|e| (&e.name, storage::digest(e.source.as_bytes())))
                .collect();
            storage::digest(&serde_json::to_vec(&(factory, keys)).expect("catalogue keys"))
        }
    };
    Ok(Catalog { entries, digest })
}

type Definitions<'a> = BTreeMap<&'static str, (&'a str, &'a str, String)>;

impl Catalog {
    fn definitions(&self) -> Result<Definitions<'_>> {
        let mut result = BTreeMap::new();
        for entry in &self.entries {
            let (kind, role) = word::template_metadata(&entry.source)
                .map_err(|e| Error::Word(format!("{} — {e}", entry.name)))?;
            let Some(&key) = TYPES.iter().find(|k| k.eq_ignore_ascii_case(&kind)) else {
                return Err(Error::Word(format!(
                    "{} — неизвестный doc_type {kind}",
                    entry.name
                )));
            };
            if result
                .insert(key, (entry.name.as_str(), entry.source.as_str(), role))
                .is_some()
            {
                return Err(Error::Word(format!(
                    "Оставьте один шаблон T_*.md для {key}."
                )));
            }
        }
        if !result.contains_key("ST") && !self.entries.iter().any(|e| e.name == PRIMARY) {
            let (_, role) = word::template_metadata(TEST_TEMPLATE).map_err(Error::Word)?;
            result.insert("ST", ("synthetic", TEST_TEMPLATE, role));
        }
        Ok(result)
    }

    fn select(&self, kind: &str) -> Result<(&str, &str)> {
        let profiles = self.definitions()?;
        if let Some((name, source, _)) = profiles.get(kind) {
            return Ok((name, source));
        }
        if kind == "ST" {
            return Err(Error::Word(
                "В шаблоне стандарта требуется doc_type: ST".into(),
            ));
        }
        Ok(("minimal", TEST_TEMPLATE))
    }

    pub fn name(&self, kind: &str) -> Result<&str> {
        self.select(kind).map(|(name, _)| name)
    }

    pub(crate) fn exporter(&self, doc: &Document) -> Result<(word::DocxExporter, String)> {
        let (name, source) = self.select(doc.doc_type())?;
        let source = word::expand_template(source, doc).map_err(Error::Word)?;
        let exporter = word::DocxExporter::new(doc.doc_type(), &source).map_err(Error::Word)?;
        let label = if !exporter.uses_template() {
            "minimal".into()
        } else if name == PRIMARY {
            crate::TEMPLATE.into()
        } else {
            name.to_string()
        };
        Ok((exporter, label))
    }

    /// Preview only. A factory form is never substituted for the user's Markdown.
    pub fn preview(&self, doc: &Document) -> Result<String> {
        let (name, source) = self.select(doc.doc_type())?;
        if name == "minimal" {
            return Err(Error::Word("Для этого типа нет файла T_*.md.".into()));
        }
        word::expand_template(source, doc).map_err(Error::Word)
    }
}

pub fn list() -> Result<Vec<TemplateInfo>> {
    Ok(load()?
        .definitions()?
        .into_iter()
        .map(|(kind, (name, _, role))| TemplateInfo {
            doc_type: kind.into(),
            name: name.into(),
            hms_level: hms_level(kind),
            approver_role: role,
        })
        .collect())
}
