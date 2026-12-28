//! Collection addresses belong to a document snapshot. All indices inside Rust
//! are zero-based. The wire format uses one-based positions like the form.
//! Table addresses are local to an appendix, printed numbers span all appendices.
use crate::{Document, DomainError};
use std::{fmt, str::FromStr};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeId {
    Appendix(usize),
    Table(usize, usize),
    Link(usize),
    Term(usize),
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Appendix(a) => write!(f, "a{}", a + 1),
            Self::Table(a, t) => write!(f, "a{}.t{}", a + 1, t + 1),
            Self::Link(i) => write!(f, "l{}", i + 1),
            Self::Term(i) => write!(f, "t{}", i + 1),
        }
    }
}

impl FromStr for NodeId {
    type Err = DomainError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        fn index(s: &str) -> Result<usize, DomainError> {
            if s.starts_with('0') || !s.bytes().all(|c| c.is_ascii_digit()) {
                return Err(DomainError::NotFound);
            }
            s.parse::<usize>()
                .map(|n| n - 1)
                .map_err(|_| DomainError::NotFound)
        }
        if let Some(app) = raw.strip_prefix('a') {
            if let Some((a, t)) = app.split_once(".t") {
                return Ok(Self::Table(index(a)?, index(t)?));
            }
            return Ok(Self::Appendix(index(app)?));
        }
        if let Some(link) = raw.strip_prefix('l') {
            return Ok(Self::Link(index(link)?));
        }
        if let Some(term) = raw.strip_prefix('t') {
            return Ok(Self::Term(index(term)?));
        }
        Err(DomainError::NotFound)
    }
}

impl NodeId {
    pub fn field(self) -> &'static str {
        match self {
            Self::Appendix(_) => "body.appendices",
            Self::Table(..) => "body.appendices.tables",
            Self::Link(_) => "body.related_documents",
            Self::Term(_) => "body.terms",
        }
    }

    /// Keep a batch's named references on the same row after re-numbering.
    pub fn after_remove(self, deleted: Self) -> Option<Self> {
        fn shift(index: usize, removed: usize) -> Option<usize> {
            match index.cmp(&removed) {
                std::cmp::Ordering::Less => Some(index),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some(index - 1),
            }
        }
        use NodeId::*;
        Some(match (self, deleted) {
            (Appendix(a), Appendix(i)) => Appendix(shift(a, i)?),
            (Table(a, t), Appendix(i)) => Table(shift(a, i)?, t),
            (Table(a, t), Table(i, j)) if a == i => Table(a, shift(t, j)?),
            (Link(a), Link(i)) => Link(shift(a, i)?),
            (Term(a), Term(i)) => Term(shift(a, i)?),
            _ => self,
        })
    }
}

impl Document {
    /// A snapshot-local address. Its meaning must survive later renumbering.
    pub fn contains_node(&self, id: &str) -> bool {
        if id.starts_with('s') {
            return self.sections().iter().any(|node| node.id == id);
        }
        let data = self.snapshot();
        match id.parse() {
            Ok(NodeId::Appendix(i)) => i < data.appendices.len(),
            Ok(NodeId::Table(a, t)) => data
                .appendices
                .get(a)
                .is_some_and(|app| t < app.tables.len()),
            Ok(NodeId::Link(i)) => i < data.related_documents.len(),
            Ok(NodeId::Term(i)) => i < data.terms.len(),
            Err(_) => false,
        }
    }

    pub fn table_number(&self, appendix: usize, table: usize) -> Option<usize> {
        let apps = &self.snapshot().appendices;
        apps.get(appendix)?.tables.get(table)?;
        Some(
            apps[..appendix]
                .iter()
                .map(|app| app.tables.len())
                .sum::<usize>()
                + table
                + 1,
        )
    }
}
