use document_core::{Document, field_hint};
use docx_rs::*;

// Column widths in twentieths of a point (567 dxa/cm).
const HEADER: [usize; 5] = [3679, 2319, 1440, 1377, 1451];
pub const LRI: [usize; 5] = [1343, 901, 2063, 2109, 3849];

pub fn fonts(name: &str) -> RunFonts {
    RunFonts::new()
        .ascii(name)
        .hi_ansi(name)
        .east_asia(name)
        .cs(name)
}

fn spacing() -> LineSpacing {
    LineSpacing::new()
        .line_rule(LineSpacingType::Auto)
        .line(276)
}

fn paragraph_style(id: String, name: String) -> Style {
    Style::new(id, StyleType::Paragraph)
        .name(name)
        .q_format(false)
        .fonts(fonts("Roboto"))
        .color("000000")
        .size(18)
}

pub fn heading_style(i: i32) -> Style {
    paragraph_style(format!("Heading{i}"), format!("Heading {i}"))
        .based_on("Normal")
        .line_spacing(spacing().after(120))
        .indent(Some((i - 1) * 425), None, None, None)
        .outline_lvl((i - 1) as usize)
}

fn styles() -> Docx {
    // Keep Normal as the root style without a self-reference.
    let normal = paragraph_style("Normal".into(), "Normal".into()).line_spacing(spacing());
    let mut out = Docx::new().add_style(normal);
    out.document_rels.has_numberings = true;
    for i in 1..=5 {
        out = out.add_style(heading_style(i));
    }
    for i in 1..=3 {
        out = out.add_style(
            paragraph_style(format!("TOC{i}"), format!("toc {i}"))
                .based_on("Normal")
                .line_spacing(spacing().after(60))
                .indent(Some((i - 1) * 425), None, None, None),
        );
    }
    // ID 1 is reserved by docx-rs. Use distinct IDs for our two list definitions.
    for id in [BULLET, DECIMAL] {
        out = out
            .add_abstract_numbering(AbstractNumbering::new(id).add_level(list_level(id, 0)))
            .add_numbering(Numbering::new(id, id));
    }
    out
}

const BULLET: usize = 2;
pub const DECIMAL: usize = 3;

fn list_level(id: usize, depth: usize) -> Level {
    let (kind, pattern) = if id == DECIMAL {
        ("decimal", format!("%{}.", depth + 1))
    } else {
        ("bullet", "•".to_owned())
    };
    Level::new(
        depth,
        Start::new(1),
        NumberFormat::new(kind),
        LevelText::new(pattern),
        LevelJc::new("left"),
    )
    .indent(
        Some(1145 + 425 * depth as i32),
        Some(SpecialIndentType::Hanging(360)),
        None,
        None,
    )
}

// A separate instance restarts each ordered list without disrupting the
// parent. Expand only those abstract levels that the input actually uses.
pub fn start_list(
    doc: &mut Docx,
    start: Option<u64>,
    depth: usize,
    next_id: &mut usize,
) -> Result<usize, String> {
    if depth >= 9 {
        return Err("Для выпуска Word сократите вложенность списка до 9 уровней.".into());
    }
    let kind = if start.is_some() { DECIMAL } else { BULLET };
    let definition = doc
        .numberings
        .abstract_nums
        .iter_mut()
        .find(|a| a.id == kind)
        .ok_or("Не найден стиль списка Word.")?;
    while definition.levels.len() <= depth {
        definition
            .levels
            .push(list_level(kind, definition.levels.len()));
    }
    let Some(start) = start else {
        return Ok(BULLET);
    };
    let id = *next_id;
    *next_id += 1;
    let mut list = Numbering::new(id, DECIMAL);
    if start != 1 {
        list = list.add_override(LevelOverride::new(depth).start(start as usize));
    }
    if id == DECIMAL {
        if let Some(first) = doc.numberings.numberings.iter_mut().find(|n| n.id == id) {
            *first = list;
        }
    } else {
        doc.numberings.numberings.push(list);
    }
    Ok(id)
}

pub fn table(rows: Vec<TableRow>, widths: Vec<usize>) -> Table {
    use TableBorderPosition::*;
    let mut t = Table::new(rows)
        .width(5000, WidthType::Pct)
        .set_grid(widths)
        .align(TableAlignmentType::Center);
    for edge in [Top, Left, Bottom, Right, InsideH, InsideV] {
        t = t.set_border(TableBorder::new(edge).size(4));
    }
    t
}

pub fn cell(p: Paragraph, before: bool) -> TableCell {
    let mut space = LineSpacing::new().after(0);
    if before {
        space = space.before(240);
    }
    TableCell::new()
        .vertical_align(VAlignType::Center)
        .add_paragraph(p.align(AlignmentType::Center).line_spacing(space))
}

fn field(instr: InstrText) -> Run {
    Run::new()
        .add_field_char(FieldCharType::Begin, true)
        .add_instr_text(instr)
        .add_field_char(FieldCharType::Separate, false)
        .add_field_char(FieldCharType::End, false)
}

fn revision_date(value: &str) -> String {
    let b = value.as_bytes();
    if b.len() == 10 && value.is_ascii() {
        if b[4] == b'-' && b[7] == b'-' {
            return format!("{}.{}.{}", &value[8..], &value[5..7], &value[..4]);
        } else if b[2] == b'/' && b[5] == b'/' {
            return value.replace('/', ".");
        }
    }
    value.into()
}

// The header, footer and title page are laid out separately from the Markdown body.
fn metadata<'a>(doc: &'a Document, key: &str) -> &'a str {
    let value = doc.meta(key.trim_start_matches("meta."));
    if value.trim().is_empty() {
        field_hint(key)
    } else {
        value
    }
}

fn header(doc: &Document) -> Header {
    let label = |s: &str| {
        Paragraph::new().add_run(
            Run::new()
                .bold()
                .add_text(s)
                .add_break(BreakType::TextWrapping),
        )
    };
    let entry = |key: &str, val: &str| cell(label(key).add_run(Run::new().add_text(val)), false);
    let date = doc
        .change_log()
        .last()
        .filter(|r| !r.date.trim().is_empty())
        .map_or_else(|| metadata(doc, "meta.effective_date"), |r| r.date.as_str());
    let pages = label("Стр:")
        .add_run(field(InstrText::PAGE(InstrPAGE::new())))
        .add_run(Run::new().add_text(" из "))
        .add_run(field(InstrText::NUMPAGES(InstrNUMPAGES::new())));
    let top = TableRow::new(vec![
        entry("Наименование документа:", metadata(doc, "meta.title")).grid_span(2),
        entry("Номер документа:", doc.doc_id()).grid_span(3),
    ]);
    let second = TableRow::new(vec![
        entry("Владелец документа:", metadata(doc, "meta.department")),
        entry("Утвердил:", metadata(doc, "meta.approver")),
        entry("Дата ред.:", &revision_date(date)),
        entry("Номер ред.:", metadata(doc, "meta.revision")),
        cell(pages, false),
    ]);
    Header::new().add_table(table(vec![top, second], HEADER.to_vec()))
}

pub fn text_lines(mut run: Run, mut text: &str) -> Run {
    while let Some(at) = text.find(['\n', '\r']) {
        let (line, rest) = text.split_at(at);
        if !line.is_empty() {
            run = run.add_text(line);
        }
        run = run.add_break(BreakType::TextWrapping);
        text = rest.strip_prefix("\r\n").unwrap_or(&rest[1..]);
    }
    if !text.is_empty() {
        run = run.add_text(text);
    }
    run
}

fn footer(text: &str) -> Footer {
    let mut p = Paragraph::new()
        .align(AlignmentType::Center)
        .add_run(text_lines(Run::new().italic().color("595959"), text));
    p.property.borders = Some(
        ParagraphBorders::with_empty().set(
            ParagraphBorder::new(ParagraphBorderPosition::Top)
                .size(4)
                .color("000000"),
        ),
    );
    Footer::new().add_paragraph(p)
}

fn approval(doc: &Document, role: &str) -> Table {
    let protocol = metadata(doc, "meta.protocol").trim();
    let info = Run::new()
        .add_text(role)
        .add_break(BreakType::TextWrapping)
        .add_text(metadata(doc, "meta.approver"))
        .add_break(BreakType::TextWrapping)
        .add_text("ООО «БурСервис»")
        .add_break(BreakType::TextWrapping)
        .add_break(BreakType::TextWrapping)
        .add_text(format!(
            "{}, Протокол № {protocol}",
            metadata(doc, "meta.effective_date")
        ));
    let cells = vec![
        TableCell::new()
            .width(5998, WidthType::Dxa)
            .add_paragraph(Paragraph::new()),
        TableCell::new()
            .width(4269, WidthType::Dxa)
            .add_paragraph(
                Paragraph::new()
                    .line_spacing(LineSpacing::new().after(120))
                    .add_run(Run::new().bold().add_text("УТВЕРЖДЕНО")),
            )
            .add_paragraph(Paragraph::new().add_run(info)),
    ];
    table(vec![TableRow::new(cells)], vec![5998, 4269])
        .align(TableAlignmentType::Left)
        .indent(57)
}

pub fn title_and_contents(doc: &Document, fallback_role: &str) -> Docx {
    let mut out = styles()
        .page_size(11906, 16838)
        .page_margin(
            PageMargin::new()
                .top(1984)
                .bottom(1134)
                .left(1134)
                .right(1134)
                // The original omits these attributes (half an inch).
                // docx-rs otherwise writes 851 and 992 twips.
                .header(720)
                .footer(720),
        )
        .header(header(doc))
        .footer(footer(metadata(doc, "meta.footer_text")));
    let role = match doc.meta("approver_role").trim() {
        "" => fallback_role,
        role => role,
    };
    out = if role.trim().is_empty() {
        out.add_paragraph(Paragraph::new())
    } else {
        out.add_table(approval(doc, role))
    };
    for _ in 0..8 {
        out = out.add_paragraph(Paragraph::new());
    }
    let page_break = || Paragraph::new().add_run(Run::new().add_break(BreakType::Page));
    let toc = InstrToC::new()
        .heading_styles_range(1, 3)
        .hyperlink()
        .hide_tab_and_page_numbers_in_webview()
        .use_applied_paragraph_line_level();
    out.add_paragraph(
        Paragraph::new().align(AlignmentType::Center).add_run(
            Run::new()
                .size(44)
                .bold()
                .add_text(metadata(doc, "meta.title")),
        ),
    )
    .add_paragraph(page_break())
    .add_paragraph(
        Paragraph::new()
            .align(AlignmentType::Center)
            .line_spacing(LineSpacing::new().before(240).after(120))
            .add_run(Run::new().add_text("Содержание")),
    )
    .add_paragraph(Paragraph::new().add_run(field(InstrText::TOC(toc))))
    .add_paragraph(page_break())
}
