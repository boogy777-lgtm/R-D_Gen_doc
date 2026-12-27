//! A section occupies one contiguous range in preorder. Rotate whole ranges,
//! never copy their contents. The same address transform drives renumbering,
//! the GUI's field buffers and named references within a CLI batch.
use crate::{ChangeSet, Document, DomainError, NodeId, Section};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, ops::Range};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Up,
    Down,
    Indent,
    Outdent,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Remap {
    Section { from: String, to: Option<String> },
    Row { from: NodeId, to: Option<NodeId> },
}

impl ChangeSet {
    /// Resolve an address from the snapshot before this operation. Deleted
    /// nodes (including descendants) have no successor, even if an adjacent
    /// sibling now happens to occupy their old address.
    pub fn after(&self, id: &str) -> Option<String> {
        match &self.remap {
            Some(Remap::Section { from, to }) if id.starts_with('s') => {
                section_after(id, from, to.as_deref()).map(Cow::into_owned)
            }
            Some(Remap::Row { from, to }) => {
                let Ok(current) = id.parse::<NodeId>() else {
                    return Some(id.to_owned());
                };
                match to {
                    None => current.after_remove(*from),
                    Some(to) => Some(current.after_swap(*from, *to)),
                }
                .map(|node| node.to_string())
            }
            _ => Some(id.to_owned()),
        }
    }
}

impl NodeId {
    fn after_swap(self, from: Self, to: Self) -> Self {
        match (self, from, to) {
            (Self::Table(a, t), Self::Appendix(i), Self::Appendix(j)) if a == i => {
                Self::Table(j, t)
            }
            (Self::Table(a, t), Self::Appendix(i), Self::Appendix(j)) if a == j => {
                Self::Table(i, t)
            }
            _ if self == from => to,
            _ if self == to => from,
            _ => self,
        }
    }
}

/// Split the address into a sibling prefix (including the separator) and index.
fn split(id: &str) -> (&str, usize) {
    let pos = id.rfind('.').map_or(1, |dot| dot + 1);
    let (prefix, index) = id.split_at(pos);
    (prefix, index.parse().expect("validated section number"))
}

fn shift(id: &str, pivot: &str, insert: bool) -> Option<String> {
    let (prefix, index) = split(pivot);
    let tail = id.strip_prefix(prefix)?;
    let (part, suffix) = tail.split_at(tail.find('.').unwrap_or(tail.len()));
    let n: usize = part.parse().ok()?;
    if insert && n >= index {
        Some(format!("{prefix}{}{suffix}", n.checked_add(1)?))
    } else if !insert && n > index {
        Some(format!("{prefix}{}{suffix}", n - 1))
    } else {
        None
    }
}

// Treat relocation as one cut followed by an insertion. "s4.1" must not
// capture "s4.10", but it must capture "s4.1.2".
fn section_after<'a>(id: &'a str, from: &str, to: Option<&str>) -> Option<Cow<'a, str>> {
    if let Some(suffix) = id.strip_prefix(from)
        && (suffix.is_empty() || suffix.starts_with('.'))
    {
        return Some(Cow::Owned(format!("{}{suffix}", to?)));
    }
    let cut = shift(id, from, false);
    let current = cut.as_deref().unwrap_or(id);
    Some(
        to.and_then(|to| shift(current, to, true))
            .or(cut)
            .map_or(Cow::Borrowed(id), Cow::Owned),
    )
}

fn subtree(nodes: &[Section], id: &str) -> Result<Range<usize>, DomainError> {
    let start = nodes
        .iter()
        .position(|node| node.id == id)
        .ok_or(DomainError::NotFound)?;
    Ok(start..end(nodes, start))
}

fn end(nodes: &[Section], start: usize) -> usize {
    let id = &nodes[start].id;
    start
        + 1
        + nodes[start + 1..]
            .iter()
            .take_while(|node| {
                node.id
                    .strip_prefix(id)
                    .is_some_and(|tail| tail.starts_with('.'))
            })
            .count()
}

fn renumber(nodes: &mut [Section], from: &str, to: Option<&str>) {
    for node in nodes {
        let next = section_after(&node.id, from, to).expect("removed subtree already detached");
        if let Cow::Owned(next) = next {
            node.number.clear();
            node.number.push_str(&next[1..]);
            node.parent_id = next.rsplit_once('.').map(|(parent, _)| parent.to_owned());
            node.id = next;
        }
    }
}

enum Plan {
    Section {
        range: Range<usize>,
        left: usize,
        to: String,
    },
    Row(NodeId, NodeId),
}

impl Document {
    /// Validate before touching data, including the deepest descendant.
    fn plan(&self, id: &str, direction: Direction) -> Result<Plan, DomainError> {
        use Direction::*;
        let invalid = || DomainError::MoveBoundary;
        if !id.starts_with('s') {
            let from: NodeId = id.parse()?;
            let neighbor = |i: usize, len: usize| {
                if i >= len {
                    return Err(DomainError::NotFound);
                }
                match direction {
                    Up if i > 0 => Ok(i - 1),
                    Down if i + 1 < len => Ok(i + 1),
                    _ => Err(invalid()),
                }
            };
            let to = match from {
                NodeId::Appendix(i) => NodeId::Appendix(neighbor(i, self.data.appendices.len())?),
                NodeId::Table(a, i) => {
                    let app = self.data.appendices.get(a).ok_or(DomainError::NotFound)?;
                    NodeId::Table(a, neighbor(i, app.tables.len())?)
                }
                NodeId::Term(i) => NodeId::Term(neighbor(i, self.data.terms.len())?),
                NodeId::Link(i) => NodeId::Link(neighbor(i, self.data.related_documents.len())?),
            };
            return Ok(Plan::Row(from, to));
        }
        let nodes = self.sections();
        let part = subtree(nodes, id)?;
        let parent = &nodes[part.start].parent_id;
        let (range, left, to) = match direction {
            Up | Indent => {
                let previous = nodes[..part.start]
                    .iter()
                    .rposition(|s| s.parent_id == *parent)
                    .ok_or_else(invalid)?;
                let sibling = &nodes[previous].id;
                if direction == Up {
                    (previous..part.end, part.start - previous, sibling.clone())
                } else {
                    if nodes[part.clone()]
                        .iter()
                        .any(|s| s.number.split('.').count() >= 5)
                    {
                        return Err(DomainError::Depth);
                    }
                    let n = 1 + nodes[previous + 1..part.start]
                        .iter()
                        .filter(|s| s.parent_id.as_ref() == Some(sibling))
                        .count();
                    (part.start..nodes.len(), 0, format!("{sibling}.{n}"))
                }
            }
            Down => {
                let next = nodes
                    .get(part.end)
                    .filter(|s| s.parent_id == *parent)
                    .ok_or_else(invalid)?;
                (
                    part.start..end(nodes, part.end),
                    part.len(),
                    next.id.clone(),
                )
            }
            Outdent => {
                let parent = parent.as_ref().ok_or_else(invalid)?;
                let (prefix, n) = split(parent);
                let last = part.end
                    + nodes[part.end..]
                        .iter()
                        .take_while(|s| {
                            s.id.strip_prefix(parent)
                                .is_some_and(|tail| tail.starts_with('.'))
                        })
                        .count();
                (part.start..last, part.len(), format!("{prefix}{}", n + 1))
            }
        };
        Ok(Plan::Section { range, left, to })
    }

    pub fn can_move(&self, id: &str, direction: Direction) -> bool {
        self.plan(id, direction).is_ok()
    }

    pub(crate) fn move_node(
        &mut self,
        id: String,
        direction: Direction,
    ) -> Result<Remap, DomainError> {
        match self.plan(&id, direction)? {
            Plan::Section { range, left, to } => {
                let nodes = &mut self.data.sections;
                let start = range.start;
                let stop = match direction {
                    Direction::Up | Direction::Down => range.end,
                    _ => nodes.len(),
                };
                nodes[range].rotate_left(left);
                renumber(&mut nodes[start..stop], &id, Some(&to));
                Ok(Remap::Section {
                    from: id,
                    to: Some(to),
                })
            }
            Plan::Row(from, to) => {
                use NodeId::*;
                match (from, to) {
                    (Appendix(a), Appendix(b)) => self.data.appendices.swap(a, b),
                    (Table(a, i), Table(_, j)) => self.data.appendices[a].tables.swap(i, j),
                    (Term(i), Term(j)) => self.data.terms.swap(i, j),
                    (Link(i), Link(j)) => self.data.related_documents.swap(i, j),
                    _ => unreachable!("a move stays within its collection"),
                }
                Ok(Remap::Row { from, to: Some(to) })
            }
        }
    }

    pub(crate) fn remove_section(&mut self, id: &str) -> Result<(), DomainError> {
        let nodes = &mut self.data.sections;
        let part = subtree(nodes, id)?;
        let start = part.start;
        nodes.drain(part);
        renumber(&mut nodes[start..], id, None);
        Ok(())
    }
}
