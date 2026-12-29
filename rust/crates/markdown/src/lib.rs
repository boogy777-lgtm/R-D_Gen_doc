//! The project dialect is stricter than CommonMark. A write must re-open as the
//! same document; ambiguous boundaries and unrepresentable values are rejected.
mod parse;
mod syntax;

use document_core::{Document, DomainError};
use std::fmt::Write;
use syntax::*;
use thiserror::Error;

pub use parse::decode;
pub use syntax::decode_revision_description;

#[derive(Debug, Error)]
pub enum MarkdownError {
    #[error("Проверьте YAML в начале документа")]
    Yaml,
    #[error("Требуется ручная проверка устаревших полей basis_card или version")]
    Legacy,
    #[error("Неоднозначная структура Markdown в блоке {0}")]
    Structure(&'static str),
    #[error("Изменения не сохранятся без потерь. Проверьте разделители и заголовки Markdown")]
    Lossy,
    #[error(transparent)]
    Domain(#[from] DomainError),
}

fn block(out: &mut String, label: &str, value: &str) {
    out.push_str(label);
    out.push_str("\n\n");
    if !value.is_empty() {
        out.push_str(value);
        out.push_str("\n\n");
    }
}

fn link(value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    format!("{LINK_OPEN}{}{LINK_CLOSE}", escape(value))
}

pub fn encode(document: &Document) -> Result<String, MarkdownError> {
    if let Some(raw) = document.original() {
        return Ok(raw.to_owned());
    }
    let data = document.snapshot();
    let output = if let Some((raw, changed)) = document.imported_source() {
        let (first, rest) = raw.split_once('\n').ok_or(MarkdownError::Yaml)?;
        let eol = if first.ends_with('\r') { "\r\n" } else { "\n" };
        let (yaml, body) = rest
            .split_once(&format!("{eol}---{eol}"))
            .ok_or(MarkdownError::Yaml)?;
        let header = if changed {
            patch_metadata(yaml, data, eol)?
        } else {
            yaml.to_owned()
        };
        if document.original_body_is_current() {
            format!("{first}\n{header}{eol}---{eol}{body}")
        } else {
            let mut out = encode_body(data);
            if eol != "\n" {
                out = out.replace('\n', eol);
            }
            format!("{first}\n{header}{eol}---{eol}{eol}{out}")
        }
    } else {
        let yaml = serde_saphyr::to_string(&data.metadata).map_err(|_| MarkdownError::Yaml)?;
        format!(
            "---\n{}\n---\n\n{}",
            yaml.trim_end_matches('\n'),
            encode_body(data)
        )
    };
    if decode(&output)? != *document {
        return Err(MarkdownError::Lossy);
    }
    Ok(output)
}

fn encode_body(data: &document_core::Snapshot) -> String {
    let mut out = String::new();
    block(&mut out, PURPOSE, &data.purpose);
    block(&mut out, SCOPE, &data.scope);
    block(&mut out, TERMS, "");
    for term in &data.terms {
        writeln!(
            out,
            "{TERM}{}{DEFINITION}{}",
            escape(&term.term),
            escape(&term.definition)
        )
        .unwrap();
    }
    if !data.terms.is_empty() {
        out.push('\n');
    }

    // Keep dotted H2 paths readable by the original C# parser. Import also
    // accepts the deeper heading levels produced by DocumentBodyToMarkdown.
    for s in &data.sections {
        let mut heading = format!("{SECTION}{}", s.number);
        if !s.title.is_empty() {
            write!(heading, " {}", escape(&s.title)).unwrap();
        }
        block(&mut out, &heading, &s.body);
    }
    block(&mut out, TRAINING, "");
    block(&mut out, PRIMARY, &data.primary_training);
    block(&mut out, RECURRENT, &data.recurrent_training);
    block(&mut out, REFERENCES, "");
    block(&mut out, PARENT, &link(&data.parent_document));
    block(&mut out, RELATED, "");
    for related in &data.related_documents {
        writeln!(out, "{BULLET}{}", link(related)).unwrap();
    }
    if !data.related_documents.is_empty() {
        out.push('\n');
    }
    block(&mut out, LOG, "");
    writeln!(out, "{LOG_HEADER}\n{LOG_RULE}").unwrap();
    for row in &data.change_log {
        out.push('|');
        for value in [&row.date, &row.revision, &row.author, &row.reviewer] {
            write!(out, " {} |", escape(value)).unwrap();
        }
        writeln!(out, " {} |", encode_revision_description(&row.description)).unwrap();
    }
    out.push('\n');
    let mut n = 0;
    for (i, app) in data.appendices.iter().enumerate() {
        block(
            &mut out,
            &format!("{APPENDIX}{}", i + 1),
            &escape(&app.title),
        );
        if !app.body.is_empty() {
            writeln!(out, "{}\n", app.body).unwrap();
        }
        for table in &app.tables {
            n += 1;
            let mut label = format!("{TABLE}{n}");
            if !table.title.is_empty() {
                write!(label, ": {}", escape(&table.title)).unwrap();
            }
            block(&mut out, &label, &table.body);
        }
    }
    out.truncate(out.trim_end_matches('\n').len());
    out
}

// Replace only unambiguous tokens located by the YAML parser. JSON
// literals are valid YAML flow values, even when the new text contains '#' or LF.
fn patch_metadata(
    yaml: &str,
    data: &document_core::Snapshot,
    eol: &str,
) -> Result<String, MarkdownError> {
    use serde_json::Value;
    use serde_saphyr::Spanned;
    use std::collections::BTreeMap;

    let mut baseline = document_core::Snapshot::with_defaults();
    parse::read_yaml(yaml, &mut baseline)?;
    let positions: BTreeMap<String, Spanned<Value>> =
        serde_saphyr::from_str(yaml).map_err(|_| MarkdownError::Yaml)?;
    let mut header = yaml.to_owned();
    let mut replacements = Vec::new();
    for (key, value) in &data.metadata {
        if baseline.metadata.get(key) == Some(value) {
            continue;
        }
        let old_key = LEGACY_KEYS
            .iter()
            .find(|(_, current)| *current == key)
            .map(|(old, _)| *old);
        let Some(token) = positions.get(key).or_else(|| positions.get(old_key?)) else {
            write!(header, "{eol}{key}: {value}").unwrap();
            continue;
        };
        let span = token.referenced.span();
        let start = span.byte_offset().ok_or(MarkdownError::Lossy)? as usize;
        if !positions.contains_key(key) {
            // Patch an unambiguous legacy key on the same line. Appending a
            // second alias would make the mapping impossible to reopen.
            let line_start = yaml[..start].rfind('\n').map_or(0, |i| i + 1);
            let name = yaml[line_start..start]
                .trim_end()
                .strip_suffix(':')
                .ok_or(MarkdownError::Lossy)?
                .trim_end();
            if Some(name) != old_key {
                return Err(MarkdownError::Lossy);
            }
            replacements.push((line_start..line_start + name.len(), key.clone()));
        }
        let len = span.byte_len().ok_or(MarkdownError::Lossy)? as usize;
        let mut range = start..start.checked_add(len).ok_or(MarkdownError::Lossy)?;
        let raw = yaml.get(range.clone()).ok_or(MarkdownError::Lossy)?;
        if token.referenced != token.defined || token.value.is_object() {
            return Err(MarkdownError::Lossy);
        }
        let mut replacement = value.to_string();
        if raw.contains(['\n', '\r']) {
            // A block scalar span starts at its first content byte, after the
            // indicator and indentation. Preserve the separator and any comment.
            let prefix = yaml[..start].trim_end();
            let marker = prefix
                .lines()
                .next_back()
                .and_then(|line| line.strip_prefix("footer_text:"))
                .map(str::trim_start)
                .filter(|s| key == "footer_text" && s.starts_with(['|', '>']))
                .ok_or(MarkdownError::Lossy)?;
            range.start = prefix.len() - marker.len();
            if raw.ends_with(eol) {
                range.end -= eol.len();
            }
            if let Some((_, comment)) = marker.split_once('#') {
                write!(replacement, " #{comment}").unwrap();
            }
        }
        // Spanned points at the opening bracket or first sequence element,
        // not at the full list. Only replace exact, verified representations.
        if token.value.is_array() && raw == "[" {
            let line = yaml[start..]
                .lines()
                .next()
                .ok_or(MarkdownError::Lossy)?
                .trim_end();
            if line.contains('#')
                || serde_saphyr::from_str::<Value>(line).ok().as_ref() != Some(&token.value)
            {
                return Err(MarkdownError::Lossy);
            }
            range.end = start + line.len();
        } else if token.value.is_array() && raw.is_empty() {
            let line = yaml[..start].rfind('\n').map_or(0, |p| p + 1);
            let block = serde_saphyr::to_string(&token.value)
                .map_err(|_| MarkdownError::Yaml)?
                .replace('\n', eol);
            let original = block.trim_end_matches(['\r', '\n']);
            let suffix = yaml[line..]
                .strip_prefix(original)
                .ok_or(MarkdownError::Lossy)?;
            if !(suffix.is_empty() || suffix.starts_with(eol)) {
                return Err(MarkdownError::Lossy);
            }
            range = line..line + original.len();
            replacement.insert_str(0, "  ");
        } else if token.value.is_array() || raw.is_empty() {
            return Err(MarkdownError::Lossy);
        }
        replacements.push((range, replacement));
    }
    replacements.sort_by_key(|(r, _)| r.start);
    let mut bound = yaml.len();
    for (range, replacement) in replacements.into_iter().rev() {
        if range.end > bound {
            return Err(MarkdownError::Lossy);
        }
        bound = range.start;
        header.replace_range(range, &replacement);
    }
    Ok(header)
}
