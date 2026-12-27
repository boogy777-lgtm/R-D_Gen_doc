//! Convert a rectangular Markdig grid to the same table events as pipe tables.
//! Work only on complete paragraphs in the Word view. Fenced examples, partial
//! grids and layouts with merged cells remain untouched in the source Markdown.
use pulldown_cmark::{Event, Parser, Tag};
use std::borrow::Cow;

pub fn normalize(body: &str) -> Cow<'_, str> {
    if !body.contains("+-") {
        return Cow::Borrowed(body);
    }
    let mut out = String::new();
    let mut copied = 0;
    for (event, range) in Parser::new(body).into_offset_iter() {
        if matches!(event, Event::Start(Tag::Paragraph))
            && body[range.clone()].starts_with("+-")
            && (range.start == 0 || body.as_bytes()[range.start - 1] == b'\n')
            && let Some(table) = grid(&body[range.clone()])
        {
            out.push_str(&body[copied..range.start]);
            out.push_str(&table);
            copied = range.end;
        }
    }
    if copied == 0 {
        Cow::Borrowed(body)
    } else {
        out.push_str(&body[copied..]);
        Cow::Owned(out)
    }
}

fn grid(source: &str) -> Option<String> {
    let mut lines = source.lines().map(str::trim_end);
    let border = lines.next()?;
    let widths = border.strip_prefix('+')?.strip_suffix('+')?;
    if widths
        .split('+')
        .any(|w| w.is_empty() || !w.bytes().all(|b| b == b'-'))
    {
        return None;
    }
    let header = border.replace('-', "=");
    let columns = widths.split('+').count();
    let mut cells = vec![String::new(); columns];
    let mut output = String::new();
    let mut rows = 0;
    let mut pending = false;
    for line in lines {
        if line == border || (rows == 0 && line == header) {
            if !pending {
                return None;
            }
            output.push('|');
            for cell in &mut cells {
                output.push_str(cell);
                output.push('|');
                cell.clear();
            }
            output.push('\n');
            if rows == 0 {
                output.push_str(&"|---".repeat(columns));
                output.push_str("|\n");
            }
            rows += 1;
            pending = false;
        } else {
            let data = line.strip_prefix('|')?.strip_suffix('|')?;
            let mut parts = data.split('|');
            for cell in &mut cells {
                let part = parts.next()?.trim();
                // Do not turn a cell-ending escape into an escaped divider.
                if part.ends_with('\\') {
                    return None;
                }
                if !part.is_empty() {
                    if !cell.is_empty() {
                        cell.push_str("<br>");
                    }
                    cell.push_str(part);
                }
            }
            if parts.next().is_some() {
                return None;
            }
            pending = true;
        }
    }
    (rows > 0 && !pending).then_some(output)
}
