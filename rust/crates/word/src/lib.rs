//! WordprocessingML adapter for the ST profile. Requires neither Word nor Avalonia.
mod blocks;
mod layout;
mod package;

use document_core::Document;
use editor::WordExporter;
use serde::Deserialize;

#[derive(Deserialize)]
struct Profile {
    doc_type: String,
    #[serde(default)]
    approver_role: String,
}

pub struct StExporter {
    profile: Profile,
    raci: bool,
    jsa: bool,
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

impl StExporter {
    pub fn has_approval(&self, document: &Document) -> bool {
        !document.meta("approver_role").trim().is_empty()
            || !self.profile.approver_role.trim().is_empty()
    }

    /// Like the C# TemplateLoader, use the Markdown template to determine the profile.
    /// The title and main content come from the same document snapshot as the MD file.
    pub fn new(template: &str) -> Result<Self, String> {
        let (yaml, body) = split_frontmatter(template)?;
        let profile: Profile =
            serde_saphyr::from_str(yaml).map_err(|_| "Invalid template front matter")?;
        if profile.doc_type != "ST" {
            return Err("Expected ST template".into());
        }
        if body.contains("tp.file.include") {
            return Err("External shields are not supported in this profile".into());
        }
        let flags = body.to_ascii_uppercase();
        Ok(Self {
            profile,
            raci: flags.contains("RACI"),
            jsa: flags.contains("JSA"),
        })
    }
}

impl WordExporter for StExporter {
    fn export(&self, document: &Document) -> Result<Vec<u8>, String> {
        if document.doc_type() != self.profile.doc_type {
            return Err("This Word profile supports ST only".into());
        }
        let md = markdown::encode(document).map_err(|e| e.to_string())?;
        let (_, body) = split_frontmatter(&md)?;
        if md.chars().any(|c| matches!(c, '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}')) {
            return Err("Invalid XML character".into());
        }
        let doc = layout::title_and_contents(document, &self.profile.approver_role);
        let doc = blocks::render(doc, body, self)?;
        package::pack(doc.build())
    }
}
