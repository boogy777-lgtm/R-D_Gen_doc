use crate::{StExporter, layout};
use docx_rs::*;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::mem;

#[derive(Default)]
struct Inline {
    bold: usize,
    italic: usize,
    link: bool,
    code: bool,
    mono_table: bool,
    quote: usize,
}

impl Inline {
    fn run(&self, text: &str, heading: bool) -> Run {
        let mut r = Run::new();
        if self.bold > 0 || heading {
            r = r.bold();
        }
        if self.italic > 0 {
            r = r.italic();
        }
        if self.link {
            r = r.color("0563C1").underline("single");
        }
        if self.code || self.mono_table {
            r = r.fonts(layout::fonts("Consolas")).size(16);
        }
        for (i, line) in text.split('\n').enumerate() {
            if i != 0 {
                r = r.add_break(BreakType::TextWrapping);
            }
            if !line.is_empty() {
                r = r.add_text(line);
            }
        }
        r
    }
}

fn section_depth(heading: &str, level: usize) -> usize {
    // The compatibility Markdown writer emits ## for dotted section paths.
    // Restore the logical heading level for the Word outline and TOC.
    if level == 2
        && let Some(number) = heading.split_whitespace().next()
        && number.split('.').all(|s| s.parse::<u32>().is_ok())
    {
        return (1 + number.split('.').count()).min(6);
    }
    level
}

pub fn render(mut doc: Docx, body: &str, profile: &StExporter) -> Result<Docx, String> {
    let mut p = Paragraph::new();
    let mut fmt = Inline::default();
    let mut lists = Vec::new();
    let mut number = None;
    let mut heading = String::new();
    let mut in_heading = false;
    let mut before = true;
    let mut rows = Vec::new();
    let mut cells = Vec::new();
    let mut grid = Vec::new();
    let mut lri = false;
    let options = Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_WIKILINKS;
    for event in Parser::new_ext(body, options) {
        match event {
            Event::Start(Tag::Heading { .. }) => {
                heading.clear();
                in_heading = true;
            }
            Event::Start(Tag::Emphasis) => fmt.italic += 1,
            Event::Start(Tag::Strong) => fmt.bold += 1,
            Event::End(TagEnd::Emphasis) => fmt.italic -= 1,
            Event::End(TagEnd::Strong) => fmt.bold -= 1,
            Event::Start(Tag::Link { link_type, .. }) => {
                fmt.link = !matches!(link_type, pulldown_cmark::LinkType::WikiLink { .. })
            }
            Event::End(TagEnd::Link) => fmt.link = false,
            Event::Start(Tag::CodeBlock(_)) => fmt.code = true,
            Event::Start(Tag::BlockQuote(_)) => fmt.quote += 1,
            Event::End(TagEnd::BlockQuote(_)) => fmt.quote -= 1,
            Event::Start(Tag::List(start)) => lists.push(if start.is_some() { 3 } else { 2 }),
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => number = lists.last().copied(),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                if in_heading {
                    heading.push_str(&text);
                }
                p = p.add_run(fmt.run(&text, in_heading));
            }
            Event::Code(text) => {
                if in_heading {
                    heading.push_str(&text);
                }
                p = p.add_run(fmt.run(&text, in_heading).fonts(layout::fonts("Consolas")));
            }
            Event::SoftBreak | Event::HardBreak => {
                p = p.add_run(Run::new().add_break(BreakType::TextWrapping))
            }
            Event::TaskListMarker(checked) => {
                p = p.add_run(Run::new().add_text(if checked { "☒ " } else { "☐ " }))
            }
            Event::Start(Tag::Table(cols)) => {
                lri = heading.starts_with("Лист регистрации") && cols.len() == 5;
                grid = if lri {
                    layout::LRI.to_vec()
                } else {
                    vec![1500; cols.len()]
                };
                let title = heading.to_uppercase();
                fmt.mono_table = (profile.raci && title.contains("RACI"))
                    || (profile.jsa && (title.contains("JSA") || title.contains("МАТРИЦА РИСКОВ")));
            }
            Event::End(TagEnd::TableCell) => {
                let mut cell = layout::cell(mem::take(&mut p));
                if lri {
                    cell = cell.width(
                        *grid.get(cells.len()).ok_or("Invalid revision table")?,
                        WidthType::Dxa,
                    );
                }
                cells.push(cell);
            }
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                let mut row = TableRow::new(mem::take(&mut cells));
                if lri {
                    row = row.row_height(if rows.is_empty() { 255.0 } else { 368.0 });
                }
                rows.push(row);
            }
            Event::End(TagEnd::Table) => {
                doc = doc.add_table(layout::table(mem::take(&mut rows), mem::take(&mut grid)));
                fmt.mono_table = false;
            }
            Event::End(
                tag @ (TagEnd::Heading(_)
                | TagEnd::Paragraph
                | TagEnd::Item
                | TagEnd::CodeBlock
                | TagEnd::HtmlBlock),
            ) => {
                fmt.code = false;
                if p.children().is_empty() {
                    number = None;
                    continue;
                }
                let mut spacing = LineSpacing::new().after(120);
                if before {
                    spacing = spacing.before(240);
                }
                before = false;
                if let TagEnd::Heading(level) = tag {
                    let level = section_depth(&heading, level as usize);
                    in_heading = false;
                    before = heading.starts_with("Лист регистрации")
                        || heading.starts_with("Приложение");
                    p = p
                        .style(&format!("Heading{level}"))
                        .page_break_before(before);
                }
                if let Some(id) = number.take() {
                    p = p.numbering(NumberingId::new(id), IndentLevel::new(0));
                }
                if fmt.quote > 0 {
                    p.property.borders = Some(
                        ParagraphBorders::with_empty().set(
                            ParagraphBorder::new(ParagraphBorderPosition::Left)
                                .size(24)
                                .color("808080")
                                .space(10),
                        ),
                    );
                    p = p.indent(Some(720), None, None, None);
                }
                doc = doc.add_paragraph(mem::take(&mut p).line_spacing(spacing));
            }
            Event::Rule => doc = doc.add_paragraph(Paragraph::new()),
            Event::Start(Tag::Image { .. }) => {
                return Err("Images are unsupported in the ST profile".into());
            }
            _ => {}
        }
    }
    Ok(doc)
}
