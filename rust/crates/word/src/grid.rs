//! Markdig grid tables are an export-only projection. Feed their cell text back
//! through the regular inline parser. Keep geometry separately by byte offset,
//! so neither reserved markers nor private HTML leak into user Markdown.
use docx_rs::{TableCell, VMergeType};
use pulldown_cmark::{Event, Parser, Tag};
use std::{borrow::Cow, collections::BTreeMap};

#[derive(Default)]
pub(crate) struct Cell {
    text: String,
    span: usize, // 0 is the covered part of a horizontal span
    vertical: Option<VMergeType>,
}

impl Cell {
    pub fn starts_vertical_merge(&self) -> bool {
        matches!(self.vertical, Some(VMergeType::Restart))
    }

    pub fn format(&self, mut cell: TableCell) -> Option<TableCell> {
        if self.span == 0 {
            return None;
        }
        if self.span > 1 {
            cell = cell.grid_span(self.span);
        }
        if let Some(v) = self.vertical {
            cell = cell.vertical_merge(v);
        }
        Some(cell)
    }
}

pub struct Normalized<'a> {
    pub body: Cow<'a, str>,
    pub grids: BTreeMap<usize, Vec<Vec<Cell>>>,
}

pub fn normalize(body: &str) -> Normalized<'_> {
    let mut result = Normalized {
        body: Cow::Borrowed(body),
        grids: BTreeMap::new(),
    };
    if !body.contains("+-") {
        return result;
    }
    let mut out = String::new();
    let mut copied = 0;
    for (event, range) in Parser::new(body).into_offset_iter() {
        if matches!(event, Event::Start(Tag::Paragraph))
            && range.start >= copied
            && body[range.clone()].starts_with("+-")
            && (range.start == 0 || body.as_bytes()[range.start - 1] == b'\n')
            // CommonMark can see a partial boundary such as "+   +---+"
            // as a new list. Collect the whole grid before invoking it again.
            && let Some((mut rows, length)) = extract(&body[range.start..])
        {
            out.push_str(&body[copied..range.start]);
            let start = out.len();
            for (i, row) in rows.iter_mut().enumerate() {
                out.push('|');
                for cell in row.iter_mut() {
                    out.push_str(&cell.text);
                    out.push('|');
                    cell.text = String::new();
                }
                out.push('\n');
                if i == 0 {
                    out.push_str(&"|---".repeat(row.len()));
                    out.push_str("|\n");
                }
            }
            result.grids.insert(start, rows);
            copied = range.start + length;
        }
    }
    if copied != 0 {
        out.push_str(&body[copied..]);
        result.body = Cow::Owned(out);
    }
    result
}

fn extract(text: &str) -> Option<(Vec<Vec<Cell>>, usize)> {
    let length = text
        .split_inclusive('\n')
        .take_while(|line| !line.trim().is_empty())
        .map(str::len)
        .sum();
    Some((grid(&text[..length])?, length))
}

// A partial boundary (+---+   + or |   +---+) continues the blank
// segment into the next row. Do not guess if the alignment is ambiguous.
fn boundary(line: &str, stops: &[usize]) -> Option<Vec<bool>> {
    if !line.is_ascii()
        || line.len() != *stops.last()? + 1
        || !stops
            .iter()
            .all(|&s| matches!(line.as_bytes()[s], b'+' | b'|'))
    {
        return None;
    }
    stops
        .windows(2)
        .map(|p| {
            let s = &line[p[0] + 1..p[1]];
            if s.bytes().all(|b| matches!(b, b'-' | b'=')) {
                Some(false)
            } else if s.trim().is_empty() {
                Some(true)
            } else {
                None
            }
        })
        .collect()
}

// Ordinary grids tolerate varying text widths. Merged cells require their
// surviving separators to align with the border (count Unicode, not bytes).
fn row_parts<'a>(line: &'a str, stops: &[usize]) -> Option<Vec<(usize, &'a str)>> {
    let parts: Vec<_> = line
        .strip_prefix('|')?
        .strip_suffix('|')?
        .split('|')
        .collect();
    if parts.len() + 1 == stops.len() {
        return Some(parts.into_iter().map(|p| (1, p)).collect());
    }
    let mut col = 0;
    let mut row = vec![];
    for part in parts {
        let next = stops
            .binary_search(&(stops[col] + part.chars().count() + 1))
            .ok()?;
        row.push((next - col, part));
        col = next;
    }
    (col + 1 == stops.len()).then_some(row)
}

fn grid(source: &str) -> Option<Vec<Vec<Cell>>> {
    let mut lines = source.lines().map(str::trim_end);
    let border = lines.next()?;
    let widths = border.strip_prefix('+')?.strip_suffix('+')?;
    if widths
        .split('+')
        .any(|w| w.is_empty() || !w.bytes().all(|b| b == b'-'))
    {
        return None;
    }
    let stops: Vec<_> = border.match_indices('+').map(|(i, _)| i).collect();
    let cols = stops.len() - 1;
    if cols > 63 {
        return None;
    } // Word table column limit
    let mut rows: Vec<Vec<Cell>> = vec![];
    let mut above = vec![false; cols];
    let mut anchors = vec![0; cols];
    let mut pending = false;
    for line in lines {
        if line.contains('+')
            && let Some(next) = boundary(line, &stops)
        {
            if !pending || next.iter().all(|&span| span) {
                return None;
            }
            above = next;
            pending = false;
            continue;
        }
        let parts = row_parts(line, &stops)?;
        if !pending {
            rows.push((0..cols).map(|_| Cell::default()).collect());
        }
        let row = rows.len() - 1;
        let mut col = 0;
        for (span, value) in parts {
            let continuation = above[col];
            if !above[col..col + span].iter().all(|&b| b == continuation) {
                return None;
            }
            if pending {
                if rows[row][col].span != span {
                    return None;
                }
            } else {
                rows[row][col].span = span;
                if continuation {
                    if rows[row.checked_sub(1)?][col].span != span {
                        return None;
                    }
                    let first = &mut rows[anchors[col]][col];
                    if first.span != span {
                        return None;
                    }
                    first.vertical = Some(VMergeType::Restart);
                    rows[row][col].vertical = Some(VMergeType::Continue);
                } else {
                    anchors[col] = row;
                }
            }
            let cell = &mut rows[anchors[col]][col].text;
            let value = value.trim();
            if value.ends_with('\\') {
                return None;
            }
            if !value.is_empty() {
                if !cell.is_empty() {
                    cell.push_str("<br>");
                }
                cell.push_str(value);
            }
            col += span;
        }
        pending = true;
    }
    (!rows.is_empty() && !pending && !above.contains(&true)).then_some(rows)
}
