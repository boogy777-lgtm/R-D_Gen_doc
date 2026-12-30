//! Shared document state. Both protocol commands and form edits use the same mutation path.
mod catalog;
mod commands;
mod movement;
mod nodes;
mod numbering;
mod revisions;
mod starter;

pub use catalog::{FieldKind, FieldSpec, catalog, field_hint};
pub use commands::{ChangeSet, Command, DomainError};
pub use movement::Direction;
pub use nodes::NodeId;
pub use revisions::{Revision, RevisionEdit, RevisionInput};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use starter::TYPES;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Term {
    pub term: String,
    pub definition: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Content {
    pub title: String,
    #[serde(default)]
    pub body: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Appendix {
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub tables: Vec<Content>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub id: String,
    pub parent_id: Option<String>,
    pub number: String,
    pub title: String,
    pub body: String,
}

impl Section {
    pub fn numbered(number: String, title: String, body: String) -> Self {
        let parent_id = number.rsplit_once('.').map(|(p, _)| format!("s{p}"));
        Self {
            id: format!("s{number}"),
            parent_id,
            number,
            title,
            body,
        }
    }
}

/// Transfer object for hydration. After validation it is only exposed by shared reference.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub metadata: BTreeMap<String, Value>,
    pub purpose: String,
    pub scope: String,
    pub terms: Vec<Term>,
    /// Preorder traversal. Each subtree occupies a contiguous range.
    pub sections: Vec<Section>,
    pub primary_training: String,
    pub recurrent_training: String,
    pub parent_document: String,
    pub related_documents: Vec<String>,
    pub change_log: Vec<Revision>,
    pub appendices: Vec<Appendix>,
}

impl Snapshot {
    pub fn with_defaults() -> Self {
        let mut data = Self::default();
        for field in catalog() {
            if let Some(key) = field.key.strip_prefix("meta.") {
                data.metadata.insert(
                    key.into(),
                    if field.kind == FieldKind::Boolean {
                        false.into()
                    } else {
                        catalog::default_text(key).into()
                    },
                );
            }
        }
        data
    }

    fn validate_tree(&self) -> Result<(), DomainError> {
        let mut count = [0; 5];
        count[0] = 3;
        let mut previous_depth = 0;

        for node in &self.sections {
            let depth = node.number.split('.').count();
            if depth > 5 {
                return Err(DomainError::Depth);
            }
            if depth > previous_depth + 1 {
                return Err(DomainError::Invalid("body.sections".into()));
            }
            count[depth - 1] += 1;
            count[depth..].fill(0);
            let mut path = String::new();
            for level in count.iter().take(depth) {
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(&level.to_string());
            }
            if path != node.number
                || node.id.strip_prefix('s') != Some(path.as_str())
                || node.parent_id != path.rsplit_once('.').map(|(p, _)| format!("s{p}"))
            {
                return Err(DomainError::Invalid("body.sections".into()));
            }
            previous_depth = depth;
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Document {
    data: Snapshot,
    original: Option<Arc<str>>,
    body_changed: bool,
    metadata_changed: bool,
}

impl PartialEq for Document {
    fn eq(&self, other: &Self) -> bool {
        self.data == other.data
    }
}
impl Eq for Document {}

impl Document {
    pub fn new(doc_type: &str, doc_id: &str) -> Result<Self, DomainError> {
        let mut data = Snapshot::with_defaults();
        data.metadata.insert("doc_type".into(), doc_type.into());
        data.metadata.insert("doc_id".into(), doc_id.into());
        data.sections = starter::starter(doc_type)
            .iter()
            .enumerate()
            .map(|(i, (title, body))| {
                Section::numbered((i + 4).to_string(), (*title).into(), (*body).into())
            })
            .collect();
        Self::restore(data, None)
    }

    pub fn restore(data: Snapshot, original: Option<&str>) -> Result<Self, DomainError> {
        let doc = Self {
            data,
            original: original.map(Arc::from),
            body_changed: false,
            metadata_changed: false,
        };
        if !TYPES.contains(&doc.doc_type()) {
            return Err(DomainError::UnknownType);
        }
        let id = doc.doc_id();
        if id.trim().is_empty() || id.trim() != id || id.chars().any(char::is_control) {
            return Err(DomainError::Invalid("meta.doc_id".into()));
        }
        doc.data.validate_tree()?;
        Ok(doc)
    }

    /// Rehydrate an unfinished edit without mistaking the imported Markdown
    /// for the current text. Original YAML is still available for patching.
    pub fn resume(data: Snapshot, baseline: Option<Self>) -> Result<Self, DomainError> {
        let mut doc = Self::restore(data, None)?;
        if let Some(mut base) = baseline {
            if base.doc_id() != doc.doc_id() || base.doc_type() != doc.doc_type() {
                return Err(DomainError::Invalid("meta.doc_id".into()));
            }
            doc.metadata_changed = doc.data.metadata != base.data.metadata;
            // Do not reformat the original Markdown body after recovering a
            // metadata-only edit. Compare without cloning the document.
            let metadata = std::mem::take(&mut doc.data.metadata);
            base.data.metadata.clear();
            doc.body_changed = doc != base;
            doc.data.metadata = metadata;
            doc.original = base.original;
        }
        Ok(doc)
    }

    pub fn original(&self) -> Option<&str> {
        if self.body_changed || self.metadata_changed {
            None
        } else {
            self.original.as_deref()
        }
    }

    /// The original Markdown body can be copied verbatim after metadata-only edits.
    pub fn original_body_is_current(&self) -> bool {
        self.original.is_some() && !self.body_changed
    }

    /// Imported bytes and whether their metadata needs patching before reuse.
    pub fn imported_source(&self) -> Option<(&str, bool)> {
        self.original.as_deref().map(|s| (s, self.metadata_changed))
    }
    pub fn snapshot(&self) -> &Snapshot {
        &self.data
    }
    pub fn meta(&self, key: &str) -> &str {
        self.data
            .metadata
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }
    pub fn doc_type(&self) -> &str {
        self.meta("doc_type")
    }
    pub fn doc_id(&self) -> &str {
        self.meta("doc_id")
    }
    pub fn title(&self) -> &str {
        self.meta("title")
    }
    pub fn revision(&self) -> &str {
        self.meta("revision")
    }
    pub fn purpose(&self) -> &str {
        &self.data.purpose
    }
    pub fn scope(&self) -> &str {
        &self.data.scope
    }
    pub fn sections(&self) -> &[Section] {
        &self.data.sections
    }
    pub fn terms(&self) -> &[Term] {
        &self.data.terms
    }
    pub fn change_log(&self) -> &[Revision] {
        &self.data.change_log
    }

    pub fn field(&self, key: &str) -> Option<Value> {
        if let Some(meta) = key
            .strip_prefix("meta.")
            .or_else(|| key.strip_prefix("extra."))
        {
            return self.data.metadata.get(meta).cloned();
        }
        Some(match key {
            "body.purpose" => json!(self.data.purpose),
            "body.scope" => json!(self.data.scope),
            "body.primary_training" => json!(self.data.primary_training),
            "body.recurrent_training" => json!(self.data.recurrent_training),
            "body.parent_document" => json!(self.data.parent_document),
            "body.related_documents" => json!(self.data.related_documents),
            "body.terms" => json!(self.data.terms),
            "body.sections" => json!(self.data.sections),
            "body.change_log" => json!(self.data.change_log),
            "body.appendices" => json!(self.data.appendices),
            "body.appendices.tables" => json!(
                self.data
                    .appendices
                    .iter()
                    .map(|a| &a.tables)
                    .collect::<Vec<_>>()
            ),
            _ => return None,
        })
    }

    pub fn required(&self, spec: &FieldSpec) -> bool {
        spec.required
            || (!self.meta("approver_role").trim().is_empty()
                && matches!(spec.key, "meta.approver" | "meta.protocol"))
    }

    pub fn missing(&self) -> Vec<&'static str> {
        catalog()
            .iter()
            .filter_map(|spec| {
                let missing = match spec.kind {
                    // Collections may be absent, but their existing rows must be complete.
                    FieldKind::Terms => self
                        .terms()
                        .iter()
                        .any(|t| t.term.trim().is_empty() || t.definition.trim().is_empty()),
                    FieldKind::Links => self
                        .data
                        .related_documents
                        .iter()
                        .any(|v| v.trim().is_empty()),
                    FieldKind::Appendices => self
                        .data
                        .appendices
                        .iter()
                        .any(|a| a.title.trim().is_empty()),
                    FieldKind::Sections => {
                        self.sections().iter().any(|s| s.title.trim().is_empty())
                            || !self.sections().iter().any(|s| {
                                let body = s.body.trim();
                                !body.is_empty()
                                    && body != spec.placeholder
                                    && body != "Раздел без заголовка — заполните описание."
                                    && !starter::starter(self.doc_type())
                                        .iter()
                                        .any(|(_, b)| b.trim() == body)
                            })
                    }
                    FieldKind::Revisions => !self.complete_log(),
                    _ if !self.required(spec) => return None,
                    _ => {
                        let value = match spec.key {
                            "body.purpose" => self.purpose(),
                            "body.scope" => self.scope(),
                            _ => self.meta(spec.key.trim_start_matches("meta.")),
                        }
                        .trim();
                        value.is_empty()
                            || value == spec.placeholder
                            || (spec.key == "meta.protocol" && matches!(value, "ХХ" | "XX"))
                    }
                };
                missing.then_some(spec.key)
            })
            .collect()
    }
}
