use crate::{
    Document, DomainError,
    commands::{edit_line, one_line},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Date, macros::format_description};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevisionInput {
    pub date: String,
    #[serde(default)]
    pub author: String,
    pub reviewer: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub date: String,
    pub revision: String,
    pub author: String,
    pub reviewer: String,
    pub description: String,
}

fn number(revision: &str) -> Option<u32> {
    let mut parts = revision.split('.');
    let n = parts.next()?.parse().ok()?;
    parts
        .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))
        .then_some(n)
}

// Metadata and the log can use different date formats. Compare calendar
// days without rewriting either spelling on import or resave.
fn parse_date(value: &str) -> Option<Date> {
    let pattern = if value.as_bytes().get(4) == Some(&b'-') {
        format_description!("[year]-[month]-[day]")
    } else {
        format_description!("[day].[month].[year]")
    };
    Date::parse(value, pattern).ok()
}

impl Revision {
    fn complete(&self) -> bool {
        parse_date(&self.date).is_some()
            && number(&self.revision).is_some()
            && one_line(&self.author)
            && one_line(&self.reviewer)
            && !self.description.trim().is_empty()
            && self.author != "ФИО автора последней редакции"
            && self.description != "Добавьте строку ЛРИ через вкладку «Настройки»"
    }
}

impl Document {
    fn synced(&self, row: &Revision) -> bool {
        let effective = self.meta("effective_date");
        self.revision()
            .strip_suffix(".0")
            .unwrap_or(self.revision())
            == row.revision
            && (effective == row.date
                || parse_date(effective).is_some_and(|day| parse_date(&row.date) == Some(day)))
    }

    pub(crate) fn complete_log(&self) -> bool {
        self.change_log()
            .last()
            .is_some_and(|r| self.synced(r) && r.complete() && r.author == self.meta("author"))
    }

    pub(crate) fn append_revision(
        &mut self,
        input: RevisionInput,
        requested: Option<String>,
    ) -> Result<(), DomainError> {
        if let Some(last) = self.change_log().last() {
            if !self.synced(last) {
                return Err(DomainError::RevisionDecision);
            }
            // Once another row is added, this one becomes read-only.
            if !last.complete() {
                return Err(DomainError::Invalid("body.change_log".into()));
            }
        }
        let max = self
            .change_log()
            .iter()
            .map(|r| r.revision.as_str())
            .chain([self.revision()])
            .try_fold(0, |max, r| number(r).map(|n| max.max(n)))
            .ok_or(DomainError::RevisionDecision)?;
        let revision = match requested {
            None => max
                .checked_add(1)
                .ok_or(DomainError::RevisionDecision)?
                .to_string(),
            Some(value) => {
                let n = value
                    .parse::<u32>()
                    .map_err(|_| DomainError::Invalid("meta.revision".into()))?;
                if n <= max || n.to_string() != value {
                    return Err(DomainError::RevisionDecision);
                }
                value
            }
        };
        let author = if input.author.is_empty() {
            self.meta("author").to_owned()
        } else {
            input.author
        };
        let row = Revision {
            revision,
            date: input.date,
            author,
            reviewer: input.reviewer,
            description: input.description,
        };
        if !row.complete() {
            return Err(DomainError::Invalid("body.change_log".into()));
        }
        for (key, value) in [
            ("revision", &row.revision),
            ("effective_date", &row.date),
            ("author", &row.author),
        ] {
            self.data.metadata.insert(key.into(), value.as_str().into());
        }
        self.data.change_log.push(row);
        Ok(())
    }
}

/// Only the three writable columns of the change log.
#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("minProperties" = 1))]
pub struct RevisionEdit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String", length(min = 1))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String", length(min = 1))]
    pub reviewer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String", length(min = 1))]
    pub description: Option<String>,
}

impl Document {
    fn writable_revision(&self, revision: &str) -> Result<&Revision, DomainError> {
        let row = self.change_log().last().ok_or(DomainError::NotFound)?;
        if row.revision != revision {
            return Err(DomainError::ReadOnly("body.change_log".into()));
        }
        if !self.synced(row) {
            return Err(DomainError::RevisionDecision);
        }
        Ok(row)
    }

    pub(crate) fn edit_revision(
        &mut self,
        revision: &str,
        value: RevisionEdit,
        allow_clear: bool,
    ) -> Result<(), DomainError> {
        self.writable_revision(revision)?;
        let invalid_line = |s: &str| !edit_line(s, allow_clear);
        if (value.author.is_none() && value.reviewer.is_none() && value.description.is_none())
            || value.author.as_deref().is_some_and(invalid_line)
            || value.reviewer.as_deref().is_some_and(invalid_line)
            || value
                .description
                .as_deref()
                .is_some_and(|s| s.trim().is_empty() && !(allow_clear && s.is_empty()))
        {
            return Err(DomainError::Invalid("body.change_log".into()));
        }
        let row = self.data.change_log.last_mut().expect("checked above");
        if let Some(author) = value.author {
            self.data
                .metadata
                .insert("author".into(), author.as_str().into());
            row.author = author;
        }
        if let Some(reviewer) = value.reviewer {
            row.reviewer = reviewer;
        }
        if let Some(description) = value.description {
            row.description = description;
        }
        Ok(())
    }

    pub(crate) fn remove_revision(&mut self, revision: &str) -> Result<(), DomainError> {
        self.writable_revision(revision)?;
        self.data.change_log.pop();
        // Keep the header consistent so a subsequent append is still possible.
        let last = self.data.change_log.last();
        for (key, value) in [
            ("revision", last.map(|row| &row.revision)),
            ("effective_date", last.map(|row| &row.date)),
            ("author", last.map(|row| &row.author)),
        ] {
            let text = value
                .map(String::as_str)
                .unwrap_or_else(|| crate::catalog::default_text(key));
            self.data.metadata.insert(key.into(), text.into());
        }
        Ok(())
    }
}
