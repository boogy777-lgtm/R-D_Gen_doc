use crate::{
    Appendix, Content, Direction, Document, FieldKind, NodeId, RevisionEdit, RevisionInput,
    Section, Term, catalog, movement::Remap,
};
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
    /// Move a row or subtree to an adjacent position. Indent and outdent are section-only.
    Move {
        id: String,
        direction: Direction,
    },
    Remove {
        id: String,
    },
    #[serde(rename = "revision.append")]
    RevisionAppend {
        value: RevisionInput,
    },
    /// Register a new row with an explicit version, without touching history.
    #[serde(rename = "revision.register")]
    RevisionRegister {
        revision: String,
        value: RevisionInput,
    },
    /// A new, never-imported document can change its identifier before its first save.
    #[serde(rename = "document.code")]
    DocumentCode {
        previous: String,
        value: String,
    },
    /// Only the last row is writable. Date and revision number stay locked.
    #[serde(rename = "revision.edit")]
    RevisionEdit {
        revision: String,
        #[serde(deserialize_with = "revision_patch")]
        #[schemars(with = "RevisionEdit")]
        value: RevisionEdit,
    },
    #[serde(rename = "revision.remove")]
    RevisionRemove {
        revision: String,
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
    #[serde(skip)]
    pub(crate) remap: Option<Remap>,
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
    #[error("Узел документа не найден")]
    NotFound,
    #[error("Перемещение невозможно. Выберите соседнюю позицию или другой уровень")]
    MoveBoundary,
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
            Self::MoveBoundary => "MOVE_BOUNDARY",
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

pub(crate) fn one_line(s: &str) -> bool {
    !s.trim().is_empty() && !s.contains(['\n', '\r'])
}

pub(crate) fn edit_line(s: &str, allow_clear: bool) -> bool {
    (allow_clear && s.is_empty()) || one_line(s)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    title: Option<String>,
    body: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TermEdit {
    term: Option<String>,
    definition: Option<String>,
}

// serde can deserialize structs from positional arrays and Option fields
// from explicit nulls. A patch must name each property and supply a value.
fn object<T: serde::de::DeserializeOwned>(value: Value, field: &str) -> Result<T, DomainError> {
    let invalid = || DomainError::Invalid(field.into());
    let fields = value.as_object().ok_or_else(invalid)?;
    if fields.values().any(Value::is_null) {
        return Err(invalid());
    }
    serde_json::from_value(value).map_err(|_| invalid())
}

fn revision_patch<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<RevisionEdit, D::Error> {
    object(Value::deserialize(deserializer)?, "body.change_log").map_err(serde::de::Error::custom)
}

fn link_value(value: Value, allow_clear: bool) -> Result<String, DomainError> {
    match value {
        Value::String(link) if edit_line(&link, allow_clear) => Ok(link),
        _ => Err(DomainError::Invalid("body.related_documents".into())),
    }
}

fn edit_content(
    title: &mut String,
    body: &mut String,
    value: Value,
    field: &str,
    allow_clear: bool,
) -> Result<(), DomainError> {
    let invalid = || DomainError::Invalid(field.into());
    let edit: Edit = object(value, field)?;
    if edit
        .title
        .as_ref()
        .is_some_and(|s| !edit_line(s, allow_clear))
        || (edit.title.is_none() && edit.body.is_none())
    {
        return Err(invalid());
    }
    if let Some(new_title) = edit.title {
        *title = new_title;
    }
    if let Some(new_body) = edit.body {
        *body = new_body;
    }
    Ok(())
}

fn remove_row<T>(items: &mut Vec<T>, index: usize) -> Result<(), DomainError> {
    if index >= items.len() {
        return Err(DomainError::NotFound);
    }
    items.remove(index);
    Ok(())
}

impl Document {
    /// Each operation validates before mutating. Failed operations keep the source bytes intact.
    pub fn apply(&mut self, command: Command) -> Result<ChangeSet, DomainError> {
        self.apply_command(command, false)
    }

    /// The local form can clear an existing value while editing a draft.
    /// Creating a row and validating a release still require complete input.
    pub fn apply_form(&mut self, command: Command) -> Result<ChangeSet, DomainError> {
        self.apply_command(command, true)
    }

    fn apply_command(
        &mut self,
        command: Command,
        allow_clear: bool,
    ) -> Result<ChangeSet, DomainError> {
        let mut remap = None;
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
                    if field == "body.parent_document" && value.contains(['\n', '\r']) {
                        return Err(DomainError::Invalid(field));
                    }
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
                value,
                ..
            } => {
                let id = self.add_row(&field, parent_id.as_deref(), value)?;
                (field, Some(id))
            }
            Command::Edit { id, value } => {
                let field = if id.starts_with('s') {
                    let section = self
                        .data
                        .sections
                        .iter_mut()
                        .find(|s| s.id == id)
                        .ok_or(DomainError::NotFound)?;
                    edit_content(
                        &mut section.title,
                        &mut section.body,
                        value,
                        "body.sections",
                        allow_clear,
                    )?;
                    "body.sections"
                } else {
                    let node: NodeId = id.parse()?;
                    allowed(node.field(), "edit")?;
                    self.edit_row(node, value, allow_clear)?;
                    node.field()
                };
                (field.into(), Some(id))
            }
            Command::Move { id, direction } => {
                let change = self.move_node(id, direction)?;
                let (field, next) = match &change {
                    Remap::Section { to, .. } => ("body.sections", to.clone()),
                    Remap::Row { from, to } => (from.field(), to.map(|row| row.to_string())),
                };
                remap = Some(change);
                (field.into(), next)
            }
            Command::Remove { id } if id.starts_with('s') => {
                self.remove_section(&id)?;
                remap = Some(Remap::Section {
                    from: id.clone(),
                    to: None,
                });
                ("body.sections".into(), Some(id))
            }
            Command::Remove { id } => {
                let node: NodeId = id.parse()?;
                allowed(node.field(), "remove")?;
                match node {
                    NodeId::Appendix(i) => remove_row(&mut self.data.appendices, i)?,
                    NodeId::Table(a, t) => {
                        let app = self
                            .data
                            .appendices
                            .get_mut(a)
                            .ok_or(DomainError::NotFound)?;
                        remove_row(&mut app.tables, t)?;
                    }
                    NodeId::Link(i) => remove_row(&mut self.data.related_documents, i)?,
                    NodeId::Term(i) => remove_row(&mut self.data.terms, i)?,
                }
                remap = Some(Remap::Row {
                    from: node,
                    to: None,
                });
                (node.field().into(), Some(id))
            }
            Command::DocumentCode { previous, value } => {
                if self.imported_source().is_some() || previous != self.doc_id() {
                    return Err(DomainError::ReadOnly("meta.doc_id".into()));
                }
                if value.is_empty()
                    || value.trim() != value
                    || value.chars().any(char::is_control)
                    || value.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
                {
                    return Err(DomainError::Invalid("meta.doc_id".into()));
                }
                self.data.metadata.insert("doc_id".into(), value.into());
                ("meta.doc_id".into(), None)
            }
            Command::RevisionRegister { revision, value } => {
                self.append_revision(value, Some(revision))?;
                ("body.change_log".into(), None)
            }
            Command::RevisionEdit { revision, value } => {
                self.edit_revision(&revision, value, allow_clear)?;
                ("body.change_log".into(), None)
            }
            Command::RevisionRemove { revision } => {
                self.remove_revision(&revision)?;
                ("body.change_log".into(), None)
            }
            Command::RevisionAppend { value } => {
                self.append_revision(value, None)?;
                ("body.change_log".into(), None)
            }
        };
        // The revision table lives in Markdown and also updates header fields.
        let body = field.starts_with("body.");
        self.body_changed |= body;
        self.metadata_changed |= !body || field == "body.change_log";
        Ok(ChangeSet { field, id, remap })
    }

    fn add_row(
        &mut self,
        field: &str,
        parent_id: Option<&str>,
        value: Value,
    ) -> Result<String, DomainError> {
        let kind = allowed(field, "add")?;
        let invalid = || DomainError::Invalid(field.into());
        if !matches!(kind, FieldKind::Sections | FieldKind::Tables) && parent_id.is_some() {
            return Err(invalid());
        }
        Ok(match kind {
            FieldKind::Sections => {
                let content: Content = object(value, field)?;
                if !one_line(&content.title) {
                    return Err(invalid());
                }
                self.add_section(parent_id, content)?
            }
            FieldKind::Terms => {
                let term: Term = object(value, field)?;
                if !one_line(&term.term) || !one_line(&term.definition) {
                    return Err(invalid());
                }
                let id = NodeId::Term(self.data.terms.len());
                self.data.terms.push(term);
                id.to_string()
            }
            FieldKind::Links => {
                let link = link_value(value, false)?;
                let id = NodeId::Link(self.data.related_documents.len());
                self.data.related_documents.push(link);
                id.to_string()
            }
            FieldKind::Appendices => {
                let app: Appendix = object(value, field)?;
                if !one_line(&app.title)
                    || app
                        .tables
                        .iter()
                        .any(|t| !t.title.is_empty() && !one_line(&t.title))
                {
                    return Err(invalid());
                }
                let id = NodeId::Appendix(self.data.appendices.len());
                self.data.appendices.push(app);
                id.to_string()
            }
            FieldKind::Tables => {
                let NodeId::Appendix(i) = parent_id.ok_or_else(invalid)?.parse()? else {
                    return Err(invalid());
                };
                let table: Content = object(value, field)?;
                if !table.title.is_empty() && !one_line(&table.title) {
                    return Err(invalid());
                }
                let app = self
                    .data
                    .appendices
                    .get_mut(i)
                    .ok_or(DomainError::NotFound)?;
                let id = NodeId::Table(i, app.tables.len());
                app.tables.push(table);
                id.to_string()
            }
            _ => return Err(invalid()),
        })
    }

    fn edit_row(
        &mut self,
        node: NodeId,
        value: Value,
        allow_clear: bool,
    ) -> Result<(), DomainError> {
        let field = node.field();
        let invalid = || DomainError::Invalid(field.into());
        match node {
            NodeId::Appendix(i) => {
                let app = self
                    .data
                    .appendices
                    .get_mut(i)
                    .ok_or(DomainError::NotFound)?;
                edit_content(&mut app.title, &mut app.body, value, field, allow_clear)?;
            }
            NodeId::Table(a, t) => {
                let row = self
                    .data
                    .appendices
                    .get_mut(a)
                    .and_then(|app| app.tables.get_mut(t))
                    .ok_or(DomainError::NotFound)?;
                edit_content(&mut row.title, &mut row.body, value, field, true)?;
            }
            NodeId::Link(i) => {
                let link = link_value(value, allow_clear)?;
                *self
                    .data
                    .related_documents
                    .get_mut(i)
                    .ok_or(DomainError::NotFound)? = link;
            }
            NodeId::Term(i) => {
                let edit: TermEdit = object(value, field)?;
                let invalid_line = |s: &str| !edit_line(s, allow_clear);
                if edit.term.as_deref().is_some_and(invalid_line)
                    || edit.definition.as_deref().is_some_and(invalid_line)
                    || (edit.term.is_none() && edit.definition.is_none())
                {
                    return Err(invalid());
                }
                let row = self.data.terms.get_mut(i).ok_or(DomainError::NotFound)?;
                if let Some(term) = edit.term {
                    row.term = term;
                }
                if let Some(definition) = edit.definition {
                    row.definition = definition;
                }
            }
        }
        Ok(())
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
