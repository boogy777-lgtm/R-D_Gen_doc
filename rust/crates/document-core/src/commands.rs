use crate::{Appendix, Content, Document, FieldKind, RevisionInput, Section, Term, catalog};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Set {
        field: String,
        value: Value,
    },
    Add {
        field: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_id: Option<String>,
        #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        value: Value,
    },
    Edit {
        id: String,
        value: Value,
    },
    #[serde(rename = "revision.append")]
    RevisionAppend {
        value: RevisionInput,
    },
    #[serde(rename = "extra.set")]
    ExtraSet {
        field: String,
        value: Value,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangeSet {
    pub field: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DomainError {
    #[error("Неизвестный тип документа")]
    UnknownType,
    #[error("Неизвестное поле {0}")]
    UnknownField(String),
    #[error("Операция недоступна для поля {0}")]
    ReadOnly(String),
    #[error("Недопустимое значение поля {0}")]
    Invalid(String),
    #[error("Раздел не найден")]
    NotFound,
    #[error("Допустимо не более пяти уровней разделов")]
    Depth,
    #[error("Сверьте номер и дату редакции с последней записью ЛРИ")]
    RevisionDecision,
}

impl DomainError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownType => "UNKNOWN_TYPE",
            Self::UnknownField(_) => "UNKNOWN_FIELD",
            Self::ReadOnly(_) => "FIELD_READ_ONLY",
            Self::Invalid(_) => "INVALID_VALUE",
            Self::NotFound => "NODE_NOT_FOUND",
            Self::Depth => "DEPTH_LIMIT",
            Self::RevisionDecision => "REVISION_DECISION_REQUIRED",
        }
    }
}

fn allowed(key: &str, op: &str) -> Result<FieldKind, DomainError> {
    let spec = catalog()
        .iter()
        .find(|f| f.key == key)
        .ok_or_else(|| DomainError::UnknownField(key.into()))?;
    if !spec.operations.contains(&op) {
        return Err(DomainError::ReadOnly(key.into()));
    }
    Ok(spec.kind)
}

fn one_line(s: &str) -> bool {
    !s.trim().is_empty() && !s.contains(['\n', '\r'])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    title: Option<String>,
    body: Option<String>,
}

impl Document {
    /// Each operation validates before mutating. Failed operations keep the source bytes intact.
    pub fn apply(&mut self, command: Command) -> Result<ChangeSet, DomainError> {
        let (field, id) = match command {
            Command::Set { field, value } => {
                let kind = allowed(&field, "set")?;
                if !matches!(
                    (kind, &value),
                    (FieldKind::Boolean, Value::Bool(_)) | (FieldKind::Text, Value::String(_))
                ) {
                    return Err(DomainError::Invalid(field));
                }
                if let Some(key) = field.strip_prefix("meta.") {
                    self.data.metadata.insert(key.into(), value);
                } else if let Value::String(value) = value {
                    let dest = match field.as_str() {
                        "body.purpose" => &mut self.data.purpose,
                        "body.scope" => &mut self.data.scope,
                        "body.primary_training" => &mut self.data.primary_training,
                        "body.recurrent_training" => &mut self.data.recurrent_training,
                        "body.parent_document" => &mut self.data.parent_document,
                        _ => return Err(DomainError::UnknownField(field)),
                    };
                    *dest = value;
                }
                (field, None)
            }
            Command::ExtraSet { field, value } => {
                allowed(&field, "extra.set")?;
                if !value
                    .as_array()
                    .is_some_and(|items| items.iter().all(Value::is_string))
                {
                    return Err(DomainError::Invalid(field));
                }
                self.data
                    .metadata
                    .insert(field.trim_start_matches("extra.").into(), value);
                (field, None)
            }
            Command::Add {
                field,
                parent_id,
                reference,
                value,
            } => {
                let kind = allowed(&field, "add")?;
                if kind != FieldKind::Sections && (parent_id.is_some() || reference.is_some()) {
                    return Err(DomainError::Invalid(field));
                }
                let invalid = || DomainError::Invalid(field.clone());
                let mut id = None;
                match kind {
                    FieldKind::Sections => {
                        let content: Content =
                            serde_json::from_value(value).map_err(|_| invalid())?;
                        if !one_line(&content.title) {
                            return Err(invalid());
                        }
                        id = Some(self.add_section(parent_id.as_deref(), content)?);
                    }
                    FieldKind::Terms => {
                        let term: Term = serde_json::from_value(value).map_err(|_| invalid())?;
                        if !one_line(&term.term) || !one_line(&term.definition) {
                            return Err(invalid());
                        }
                        self.data.terms.push(term);
                    }
                    FieldKind::Links => {
                        let Value::String(link) = value else {
                            return Err(invalid());
                        };
                        if !one_line(&link) {
                            return Err(invalid());
                        }
                        self.data.related_documents.push(link);
                    }
                    FieldKind::Appendices => {
                        let app: Appendix = serde_json::from_value(value).map_err(|_| invalid())?;
                        if !one_line(&app.title)
                            || app.tables.iter().any(|t| t.title.contains(['\n', '\r']))
                        {
                            return Err(invalid());
                        }
                        self.data.appendices.push(app);
                    }
                    _ => return Err(invalid()),
                }
                (field, id)
            }
            Command::Edit { id, value } => {
                let node = self
                    .data
                    .sections
                    .iter_mut()
                    .find(|s| s.id == id)
                    .ok_or(DomainError::NotFound)?;
                let invalid = || DomainError::Invalid("body.sections".into());
                let edit: Edit = serde_json::from_value(value).map_err(|_| invalid())?;
                if edit.title.as_ref().is_some_and(|s| !one_line(s))
                    || (edit.title.is_none() && edit.body.is_none())
                {
                    return Err(invalid());
                }
                if let Some(title) = edit.title {
                    node.title = title;
                }
                if let Some(body) = edit.body {
                    node.body = body;
                }
                ("body.sections".into(), Some(id))
            }
            Command::RevisionAppend { value } => {
                self.append_revision(value)?;
                ("body.change_log".into(), None)
            }
        };
        if field.starts_with("body.") && field != "body.change_log" {
            self.body_changed = true;
        } else {
            self.metadata_changed = true;
        }
        Ok(ChangeSet { field, id })
    }

    fn add_section(
        &mut self,
        parent: Option<&str>,
        content: Content,
    ) -> Result<String, DomainError> {
        let nodes = &mut self.data.sections;
        let (index, number) = if let Some(id) = parent {
            let start = nodes
                .iter()
                .position(|s| s.id == id)
                .ok_or(DomainError::NotFound)?;
            let path = &nodes[start].number;
            if path.split('.').count() >= 5 {
                return Err(DomainError::Depth);
            }
            let prefix = format!("{path}.");
            let mut end = start + 1;
            let mut n = 1;
            while end < nodes.len() && nodes[end].number.starts_with(&prefix) {
                if nodes[end].parent_id.as_deref() == Some(id) {
                    n += 1;
                }
                end += 1;
            }
            (end, format!("{prefix}{n}"))
        } else {
            (
                nodes.len(),
                (4 + nodes.iter().filter(|s| s.parent_id.is_none()).count()).to_string(),
            )
        };
        let node = Section::numbered(number, content.title, content.body);
        let id = node.id.clone();
        nodes.insert(index, node);
        Ok(id)
    }
}
