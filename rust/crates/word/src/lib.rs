//! WordprocessingML adapter shared by all document types. Requires neither Word nor Avalonia.
mod anchors;
mod blocks;
mod diagrams;
mod grid;
mod layout;
mod media;
mod package;
mod template;

pub use media::{is_raster, validate_raster, visit_images};
pub use template::{expand_template, resolve_template, template_metadata};

use document_core::{Document, TYPES};
use editor::WordExporter;
use serde::Deserialize;

#[derive(Deserialize)]
struct Template {
    doc_type: String,
    #[serde(default)]
    approver_role: String,
}

pub struct DocxExporter {
    doc_type: String,
    template: Option<Template>,
    raci: bool,
    jsa: bool,
    shield: bool,
    images: std::collections::BTreeMap<String, media::Picture>,
}

fn split_frontmatter(text: &str) -> Result<(&str, &str), String> {
    let source = text.trim_start_matches('\u{feff}');
    let (first, rest) = source.split_once('\n').ok_or("Missing YAML")?;
    if first.trim() != "---" {
        return Err("Missing opening YAML delimiter".into());
    }
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Ok((&rest[..offset], &rest[offset + line.len()..]));
        }
        offset += line.len();
    }
    Err("Missing closing YAML delimiter".into())
}

impl DocxExporter {
    /// TemplateCatalog loads a single T_Стандарт.md and looks it up by doc_type.
    /// DocxProfile.Create ignores the template for Basis and absent definitions.
    pub fn new(doc_type: &str, template: &str) -> Result<Self, String> {
        if !TYPES.contains(&doc_type) {
            return Err("Неизвестный тип документа".into());
        }
        let mut out = Self {
            doc_type: doc_type.into(),
            template: None,
            raci: false,
            jsa: false,
            shield: false,
            images: Default::default(),
        };
        if doc_type == "Basis" {
            return Ok(out);
        }
        let (yaml, body) = split_frontmatter(template)?;
        let definition: Template =
            serde_saphyr::from_str(yaml).map_err(|_| "Проверьте YAML в шаблоне")?;
        if !definition.doc_type.eq_ignore_ascii_case(doc_type) {
            // A mismatched replacement for the contracted ST profile is an error.
            if doc_type == "ST" {
                return Err("В шаблоне стандарта требуется doc_type: ST".into());
            }
            return Ok(out);
        }
        if body.contains("tp.file.include") {
            return Err("Не найдено включение Shield. Проверьте каталог _shields.".into());
        }
        let flags = body.to_ascii_uppercase();
        out.raci = flags.contains("RACI");
        out.jsa = flags.contains("JSA");
        out.shield = body.contains(template::SHIELD);
        out.template = Some(definition);
        Ok(out)
    }

    pub fn uses_template(&self) -> bool {
        self.template.is_some()
    }

    fn fallback_role(&self) -> &str {
        self.template.as_ref().map_or("", |t| &t.approver_role)
    }

    pub fn has_approval(&self, document: &Document) -> bool {
        !document.meta("approver_role").trim().is_empty() || !self.fallback_role().trim().is_empty()
    }
}

impl WordExporter for DocxExporter {
    fn export(&self, document: &Document) -> Result<Vec<u8>, String> {
        let md = markdown::encode(document).map_err(|e| e.to_string())?;
        self.export_markdown(document, &md)
    }
}

impl DocxExporter {
    /// Render the checked Markdown of this same document snapshot. The release
    /// path also uses these exact bytes for its .md file and image lookups.
    pub fn export_markdown(&self, document: &Document, md: &str) -> Result<Vec<u8>, String> {
        if document.doc_type() != self.doc_type {
            return Err("Профиль Word и тип документа не совпадают".into());
        }
        let (_, body) = split_frontmatter(md)?;
        if md.chars().any(|c| matches!(c, '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}')) {
            return Err("Invalid XML character".into());
        }
        let doc = layout::title_and_contents(document, self.fallback_role());
        let doc = blocks::render(doc, &grid::normalize(body), self).inspect_err(|_| {
            // docx-rs 0.4.22 resets its thread-local paragraph IDs only in
            // build(). Discarding an unfinished document would change the
            // next release's checksum after an export error on this thread.
            let _ = docx_rs::Docx::new().build();
        })?;
        package::pack(doc.build())
    }
}
