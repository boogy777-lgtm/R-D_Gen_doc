//! Shared application use cases. Infrastructure adapters live outside the editor.
use document_core::Document;

pub trait WordExporter {
    fn export(&self, document: &Document) -> Result<Vec<u8>, String>;
}

use document_core::{ChangeSet, Command, DomainError, NodeId};
use std::collections::BTreeMap;

pub trait MarkdownCodec {
    fn decode(&self, source: &str) -> Result<Document, String>;
    fn encode(&self, document: &Document) -> Result<String, String>;
}

pub struct Editor<C> {
    codec: C,
}

impl<C: MarkdownCodec> Editor<C> {
    pub fn new(codec: C) -> Self {
        Self { codec }
    }

    pub fn open(&self, source: &str) -> Result<Document, String> {
        self.codec.decode(source)
    }

    /// Reject ambiguous Markdown before it can replace the last usable version.
    pub fn preview(&self, doc: &Document) -> Result<String, String> {
        let text = self.codec.encode(doc)?;
        if self.open(&text)? != *doc {
            return Err("Повторное чтение Markdown изменило модель документа".into());
        }
        Ok(text)
    }

    pub fn export_form(
        &self,
        doc: &Document,
        exporter: &dyn WordExporter,
    ) -> Result<Vec<u8>, String> {
        exporter.export(doc)
    }

    pub fn export_saved(
        &self,
        source: &str,
        exporter: &dyn WordExporter,
    ) -> Result<Vec<u8>, String> {
        exporter.export(&self.open(source)?)
    }
}

#[derive(Debug)]
pub struct Rejected {
    pub index: usize,
    pub field: String,
    pub error: DomainError,
}

/// Consume a private working copy. A failed operation never exposes a partially edited document.
pub fn batch(
    mut document: Document,
    operations: Vec<Command>,
) -> Result<(Document, Vec<ChangeSet>), Rejected> {
    let mut names = BTreeMap::<String, String>::new();
    let mut changes = Vec::with_capacity(operations.len());
    for (index, mut operation) in operations.into_iter().enumerate() {
        let (field, alias) = match &mut operation {
            Command::Add {
                parent_id,
                field,
                reference,
                ..
            } => {
                if let Some(resolved) = parent_id.as_ref().and_then(|id| names.get(id)) {
                    *parent_id = Some(resolved.clone());
                }
                if let Some(name) = reference
                    && (name.trim().is_empty()
                        || name.parse::<NodeId>().is_ok()
                        || names.contains_key(name)
                        || name
                            .strip_prefix('s')
                            .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit())))
                {
                    return Err(Rejected {
                        index,
                        field: "ref".into(),
                        error: DomainError::Invalid("ref".into()),
                    });
                }
                (field.clone(), reference.take())
            }
            Command::Edit { id, .. } | Command::Remove { id } => {
                if let Some(resolved) = names.get(id) {
                    id.clone_from(resolved);
                }
                (id.clone(), None)
            }
            Command::RevisionAppend { .. } => ("body.change_log".into(), None),
            Command::Set { field, .. } | Command::ExtraSet { field, .. } => (field.clone(), None),
        };
        let deleting = matches!(operation, Command::Remove { .. });
        let change = document.apply(operation).map_err(|error| Rejected {
            index,
            field,
            error,
        })?;
        if deleting
            && let Some(deleted) = change.id.as_ref().and_then(|id| id.parse::<NodeId>().ok())
        {
            names.retain(|_, id| {
                let Ok(current) = id.parse::<NodeId>() else {
                    return true;
                };
                let Some(next) = current.after_remove(deleted) else {
                    return false;
                };
                *id = next.to_string();
                true
            });
        }
        if let (Some(name), Some(id)) = (alias, &change.id) {
            names.insert(name, id.clone());
        }
        changes.push(change);
    }
    Ok((document, changes))
}
