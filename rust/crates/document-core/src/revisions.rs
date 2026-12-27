use crate::{Document, DomainError};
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

impl Revision {
    fn complete(&self) -> bool {
        Date::parse(&self.date, format_description!("[day].[month].[year]")).is_ok()
            && number(&self.revision).is_some()
            && [&self.author, &self.reviewer, &self.description]
                .iter()
                .all(|v| !v.trim().is_empty() && !v.contains(['|', '\n', '\r']))
            && self.author != "ФИО автора последней редакции"
            && self.description != "Добавьте строку ЛРИ через вкладку «Настройки»"
    }
}

impl Document {
    fn synced(&self, row: &Revision) -> bool {
        self.revision()
            .strip_suffix(".0")
            .unwrap_or(self.revision())
            == row.revision
            && self.meta("effective_date") == row.date
    }

    pub(crate) fn complete_log(&self) -> bool {
        self.change_log()
            .last()
            .is_some_and(|r| self.synced(r) && r.complete() && r.author == self.meta("author"))
    }

    pub(crate) fn append_revision(&mut self, input: RevisionInput) -> Result<(), DomainError> {
        if self.change_log().last().is_some_and(|r| !self.synced(r)) {
            return Err(DomainError::RevisionDecision);
        }
        let max = self
            .change_log()
            .iter()
            .map(|r| r.revision.as_str())
            .chain([self.revision()])
            .try_fold(0, |max, r| number(r).map(|n| max.max(n)))
            .ok_or(DomainError::RevisionDecision)?;
        let revision = max
            .checked_add(1)
            .ok_or(DomainError::RevisionDecision)?
            .to_string();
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
