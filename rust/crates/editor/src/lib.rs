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

    /// A codec performing the same round trip internally can skip the second parse.
    fn checked_encode(&self, doc: &Document) -> Result<String, String> {
        let text = self.encode(doc)?;
        if self.decode(&text)? != *doc {
            return Err("Повторное чтение Markdown изменило модель документа".into());
        }
        Ok(text)
    }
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
        self.codec.checked_encode(doc)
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
    let mut names = BTreeMap::<String, Option<String>>::new();
    // Bind only referenced source nodes, and only for structural batches.
    // A tombstone prevents a deleted address from accidentally targeting its
    // successor. New rows can be referenced unambiguously by their local ref.
    if operations
        .iter()
        .any(|op| matches!(op, Command::Move { .. } | Command::Remove { .. }))
    {
        for op in &operations {
            let id = match op {
                Command::Add {
                    parent_id: Some(id),
                    ..
                }
                | Command::Edit { id, .. }
                | Command::Move { id, .. }
                | Command::Remove { id } => id,
                _ => continue,
            };
            if !names.contains_key(id) && document.contains_node(id) {
                names.insert(id.clone(), Some(id.clone()));
            }
        }
    }
    let mut changes = Vec::with_capacity(operations.len());
    for (index, mut operation) in operations.into_iter().enumerate() {
        let resolve = |id: &mut String| -> Result<(), Rejected> {
            match names.get(id) {
                Some(Some(bound)) => id.clone_from(bound),
                Some(None) => {
                    return Err(Rejected {
                        index,
                        field: id.clone(),
                        error: DomainError::NotFound,
                    });
                }
                None => {}
            }
            Ok(())
        };
        let (field, alias) = match &mut operation {
            Command::Add {
                parent_id,
                field,
                reference,
                ..
            } => {
                if let Some(parent) = parent_id {
                    resolve(parent)?;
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
            Command::Edit { id, .. } | Command::Move { id, .. } | Command::Remove { id } => {
                resolve(id)?;
                (id.clone(), None)
            }
            Command::DocumentCode { .. } => ("meta.doc_id".into(), None),
            Command::RevisionAppend { .. }
            | Command::RevisionRegister { .. }
            | Command::RevisionEdit { .. }
            | Command::RevisionRemove { .. } => ("body.change_log".into(), None),
            Command::Set { field, .. } | Command::ExtraSet { field, .. } => (field.clone(), None),
        };
        let renumber = matches!(operation, Command::Remove { .. } | Command::Move { .. });
        let change = document.apply(operation).map_err(|error| Rejected {
            index,
            field,
            error,
        })?;
        if renumber {
            for id in names.values_mut() {
                *id = id.as_deref().and_then(|previous| change.after(previous));
            }
        }
        if let (Some(name), Some(id)) = (alias, &change.id) {
            names.insert(name, Some(id.clone()));
        }
        changes.push(change);
    }
    Ok((document, changes))
}
