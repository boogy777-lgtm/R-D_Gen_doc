//! The project dialect is stricter than CommonMark. A write must re-open as the
//! same document; ambiguous boundaries and unrepresentable values are rejected.
mod parse;
mod syntax;

use document_core::{Document, DomainError};
use std::fmt::Write;
use syntax::*;
use thiserror::Error;

pub use parse::decode;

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
    let mut out = if let Some(raw) = document.unchanged_metadata_source() {
        let mut prefix_len = 0;
        for (i, line) in raw.split_inclusive('\n').enumerate() {
            prefix_len += line.len();
            if i > 0 && line.trim_end_matches(['\r', '\n']) == "---" {
                break;
            }
        }
        format!("{}\n", &raw[..prefix_len])
    } else {
        let yaml = serde_saphyr::to_string(&data.metadata).map_err(|_| MarkdownError::Yaml)?;
        format!("---\n{}\n---\n\n", yaml.trim_end_matches('\n'))
    };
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

    // C# DocumentBodyParser recognizes dotted paths at H2 only. The numeric
    // path, not the hash count, therefore carries the hierarchy on disk.
    for s in &data.sections {
        block(
            &mut out,
            &format!("{SECTION}{} {}", s.number, escape(&s.title)),
            &s.body,
        );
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
        for value in [
            &row.date,
            &row.revision,
            &row.author,
            &row.reviewer,
            &row.description,
        ] {
            write!(out, " {} |", escape(value)).unwrap();
        }
        out.push('\n');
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
    if decode(&out)? != *document {
        return Err(MarkdownError::Lossy);
    }
    Ok(out)
}
