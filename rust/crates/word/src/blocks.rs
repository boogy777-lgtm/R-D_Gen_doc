use crate::{DocxExporter, anchors::Anchors, diagrams::Diagrams, layout};
use docx_rs::*;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::mem;

#[derive(Default)]
struct Inline {
    bold: usize,
    strike: usize,
    italic: usize,
    link: bool,
    code: bool,
    mono_table: bool,
}

impl Inline {
    fn run(&self, text: &str, heading: bool) -> Run {
        let mut r = Run::new();
        if self.bold > 0 || heading {
            r = r.bold();
        }
        if self.strike > 0 {
            r = r.strike();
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
        layout::text_lines(r, text)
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

struct ParagraphFormat {
    before: bool,
    number: Option<usize>,
    quote: usize,
    shield_depth: Option<usize>,
    list_depth: usize,
}

impl ParagraphFormat {
    fn finish(&mut self, mut p: Paragraph, heading: Option<(&str, usize)>) -> Paragraph {
        let mut spacing = LineSpacing::new().after(120);
        if self.before {
            spacing = spacing.before(240);
        }
        self.before = false;
        if let Some((heading, level)) = heading {
            self.before =
                heading.starts_with("Лист регистрации") || heading.starts_with("Приложение");
            p = p
                .style(&format!("Heading{level}"))
                .indent(Some((level as i32 - 1) * 425), None, None, None)
                .page_break_before(self.before);
        }
        if let Some(id) = self.number.take() {
            p = p.numbering(
                NumberingId::new(id),
                IndentLevel::new(self.list_depth.saturating_sub(1)),
            );
        } else if self.list_depth > 0 {
            p = p.indent(
                Some(1145 + 425 * (self.list_depth as i32 - 1)),
                None,
                None,
                None,
            );
        }
        if self.quote > 0 {
            if self.shield_depth.is_some() {
                p.property.shading = Some(Shading::new().fill("F5F5F5"));
            }
            p.property.borders = Some(
                ParagraphBorders::with_empty().set(
                    ParagraphBorder::new(ParagraphBorderPosition::Left)
                        .size(24)
                        .color(if self.shield_depth.is_some() {
                            "2E75B5"
                        } else {
                            "808080"
                        })
                        .space(10),
                ),
            );
            p = p.indent(Some(720), None, None, None);
        }

        p.line_spacing(spacing)
    }
}

pub(crate) fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_WIKILINKS
        | Options::ENABLE_STRIKETHROUGH
}

// Assign release-local relationship IDs. The library's global counters vary
// across exports and must not affect the checksum on a retry.
fn hyperlink(target: &str, number: usize) -> Option<Hyperlink> {
    let (scheme, address) = target.split_once(':')?;
    if !matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "mailto"
    ) || address.is_empty()
        || target.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let mut link = Hyperlink::new(target, HyperlinkType::External);
    if let HyperlinkData::External { rid, .. } = &mut link.link {
        *rid = format!("rIdLink{number}");
    }
    Some(link)
}

pub fn render(
    mut doc: Docx,
    normalized: &crate::grid::Normalized<'_>,
    profile: &DocxExporter,
) -> Result<Docx, String> {
    let body = &normalized.body;
    let anchors = Anchors::new(body);
    let mut bookmark = None;
    let mut diagrams = Diagrams::default();
    let mut diagram_source = None;
    let mut next_list = layout::DECIMAL;
    let mut link_start = None;
    let mut link_count = 0;
    let mut image_count = 0;
    let mut geometry = None;
    let mut column = 0;
    let mut p = Paragraph::new();
    let mut fmt = Inline::default();
    let mut lists = Vec::new();
    let mut style = ParagraphFormat {
        before: true,
        number: None,
        quote: 0,
        shield_depth: None,
        list_depth: 0,
    };
    let mut heading = String::new();
    let mut in_heading = false;
    let mut rows = Vec::new();
    let mut cells = Vec::new();
    let mut grid = Vec::new();
    let mut lri = false;
    let mut sixth_heading = false;
    for (event, span) in Parser::new_ext(body, options()).into_offset_iter() {
        // The last column of revision rows is plain text. Decode the source
        // span once, before inline HTML can turn a literal <br> into a break.
        if lri && column == 4 && !rows.is_empty() {
            if !matches!(event, Event::End(TagEnd::TableCell)) {
                continue;
            }
            let description = markdown::decode_revision_description(body[span.clone()].trim());
            p = p.add_run(fmt.run(&description, false));
        }
        // CommonMark omits paragraph events inside a tight list. Complete the
        // parent before a nested block can overwrite its numbering or text.
        if style.number.is_some()
            && !p.children().is_empty()
            && matches!(
                event,
                Event::Start(
                    Tag::List(_)
                        | Tag::Table(_)
                        | Tag::CodeBlock(_)
                        | Tag::BlockQuote(_)
                        | Tag::Heading { .. }
                        | Tag::HtmlBlock
                ) | Event::Rule
            )
        {
            doc = doc.add_paragraph(style.finish(mem::take(&mut p), None));
        }
        match event {
            Event::Start(Tag::Heading { .. }) => {
                if let Some(name) = anchors.bookmark(span.start) {
                    bookmark = Some(span.start);
                    p = p.add_bookmark_start(span.start, name);
                }
                heading.clear();
                in_heading = true;
            }
            Event::Start(Tag::Emphasis) => fmt.italic += 1,
            Event::Start(Tag::Strong) => fmt.bold += 1,
            Event::Start(Tag::Strikethrough) => fmt.strike += 1,
            Event::End(TagEnd::Strikethrough) => fmt.strike -= 1,
            Event::End(TagEnd::Emphasis) => fmt.italic -= 1,
            Event::End(TagEnd::Strong) => fmt.bold -= 1,
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                // Strip the brackets, retaining target and alias.
                if let Some(link) = anchors.hyperlink(&dest_url) {
                    fmt.link = true;
                    link_start = Some((p.children.len(), link));
                } else if let pulldown_cmark::LinkType::WikiLink { has_pothole } = link_type {
                    if has_pothole {
                        p = p.add_run(fmt.run(&format!("{dest_url}|"), in_heading));
                    }
                } else {
                    fmt.link = true;
                    link_count += 1;
                    link_start = hyperlink(&dest_url, link_count).map(|h| (p.children.len(), h));
                }
            }
            Event::End(TagEnd::Link) => {
                if let Some((start, mut link)) = link_start.take() {
                    link.children = p.children.split_off(start);
                    p = p.add_hyperlink(link);
                }
                fmt.link = false;
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                if let CodeBlockKind::Fenced(language) = kind
                    && language.trim().eq_ignore_ascii_case("mermaid")
                {
                    diagram_source = Some(String::new());
                }
                fmt.code = true;
                p.property.shading = Some(Shading::new().fill("F0F0F0"));
            }
            Event::Start(Tag::BlockQuote(_)) => {
                style.quote += 1;
                if profile.shield
                    && style.shield_depth.is_none()
                    && body[span]
                        .trim_start()
                        .trim_start_matches('>')
                        .trim_start()
                        .get(..9)
                        .is_some_and(|s| s.eq_ignore_ascii_case("[!shield]"))
                {
                    style.shield_depth = Some(style.quote);
                    fmt.italic += 1;
                }
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                if style.shield_depth == Some(style.quote) {
                    style.shield_depth = None;
                    fmt.italic -= 1;
                }
                style.quote -= 1;
            }
            Event::Start(Tag::List(start)) => {
                lists.push(layout::start_list(
                    &mut doc,
                    start,
                    lists.len(),
                    &mut next_list,
                )?);
                style.list_depth = lists.len();
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                style.list_depth = lists.len();
            }
            Event::Start(Tag::Item) => style.number = lists.last().copied(),
            Event::InlineHtml(html) if matches!(html.as_ref(), "<br>" | "<br />" | "<br/>") => {
                p = p.add_run(Run::new().add_break(BreakType::TextWrapping))
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                if in_heading {
                    heading.push_str(&text);
                }
                if let Some(source) = &mut diagram_source {
                    source.push_str(&text);
                } else if lri && column == 0 && text.as_ref() == document_core::field_hint("date") {
                    // The Cyrillic date prompt is wider than a numeric date in the fixed log grid.
                    p = p.add_run(fmt.run(&text, false).size(16));
                } else {
                    p = p.add_run(fmt.run(&text, in_heading));
                }
            }
            Event::Code(text) => {
                if in_heading {
                    heading.push_str(&text);
                }
                p = p.add_run(
                    fmt.run(&text, in_heading)
                        .fonts(layout::fonts("Consolas"))
                        .shading(Shading::new().fill("F0F0F0")),
                );
            }
            Event::SoftBreak | Event::HardBreak => {
                p = p.add_run(Run::new().add_break(BreakType::TextWrapping))
            }
            Event::TaskListMarker(checked) => {
                p = p.add_run(Run::new().add_text(if checked { "☒ " } else { "☐ " }))
            }
            Event::Start(Tag::Table(cols)) => {
                geometry = normalized.grids.get(&span.start);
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
                // First paragraph after a page-break heading may be in a table.
                let mut cell = layout::cell(mem::take(&mut p), mem::take(&mut style.before));
                if lri {
                    cell = cell.width(
                        *grid.get(cells.len()).ok_or("Invalid revision table")?,
                        WidthType::Dxa,
                    );
                }
                if let Some(rows_info) = geometry {
                    let info = rows_info
                        .get(rows.len())
                        .and_then(|row| row.get(column))
                        .ok_or("Проверьте границы объединённых ячеек.")?;
                    if let Some(formatted) = info.format(cell) {
                        cells.push(formatted);
                    }
                } else {
                    cells.push(cell);
                }
                column += 1;
            }
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                if column != grid.len() || cells.is_empty() {
                    return Err("Проверьте число ячеек в строке таблицы.".into());
                }
                column = 0;
                let mut row = TableRow::new(mem::take(&mut cells));
                if lri {
                    row = row.row_height(if rows.is_empty() { 255.0 } else { 368.0 });
                }
                rows.push(row);
            }
            Event::End(TagEnd::Table) => {
                if geometry.is_some_and(|g| g.len() != rows.len()) {
                    return Err("Проверьте границы строк таблицы.".into());
                }
                // Repeating a vertically merged header alone breaks the merge.
                if rows.len() > 1
                    && !geometry
                        .is_some_and(|g| g[0].iter().any(|cell| cell.starts_vertical_merge()))
                {
                    rows[0].property = mem::take(&mut rows[0].property).cant_split();
                }
                doc = doc.add_table(layout::table(mem::take(&mut rows), mem::take(&mut grid)));
                lri = false;
                fmt.mono_table = false;
            }
            Event::End(
                tag @ (TagEnd::Heading(_)
                | TagEnd::Paragraph
                | TagEnd::Item
                | TagEnd::CodeBlock
                | TagEnd::HtmlBlock),
            ) => {
                if let Some(source) = diagram_source.take() {
                    let text = fmt.run(&source, false);
                    if let Some(picture) = diagrams.render(&source) {
                        image_count += 1;
                        p = p
                            .add_run(text.vanish())
                            .add_run(Run::new().add_image(picture.inline(image_count, 0)));
                    } else {
                        p = p.add_run(text);
                    }
                }
                fmt.code = false;
                if p.children().is_empty() {
                    p = Paragraph::new();
                    style.number = None;
                    in_heading = false;
                    continue;
                }
                let heading = if let TagEnd::Heading(level) = tag {
                    in_heading = false;
                    if let Some(id) = bookmark.take() {
                        p = p.add_bookmark_end(id);
                    }
                    let depth = section_depth(&heading, level as usize);
                    // The original style catalog ends at level 5. Supply the
                    // missing style only for documents that actually need it.
                    if depth == 6 && !sixth_heading {
                        doc = doc.add_style(layout::heading_style(6));
                        sixth_heading = true;
                    }
                    Some((heading.as_str(), depth))
                } else {
                    None
                };
                doc = doc.add_paragraph(style.finish(mem::take(&mut p), heading));
            }
            Event::Rule => doc = doc.add_paragraph(Paragraph::new()),
            Event::Start(Tag::Image { dest_url, .. }) => {
                let image = profile
                    .images
                    .get(dest_url.as_ref())
                    .ok_or("Проверьте ссылку на изображение и наличие файла в docs.")?;
                image_count += 1;
                p = p.add_run(Run::new().add_image(image.inline(image_count, grid.len())));
            }
            _ => {}
        }
    }
    Ok(doc)
}
