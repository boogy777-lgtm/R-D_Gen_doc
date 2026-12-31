use document_core::{Command, Document};
use editor::WordExporter;
use roxmltree::Document as Xml;
use serde_json::{Value, json};
use std::io::{Cursor, Read};
use word::DocxExporter;
use zip::ZipArchive;

const TEMPLATE: &str = include_str!("../../../../Migration/fixtures/T_Стандарт.md");
const REQUEST: &str = include_str!("../../../../Migration/fixtures/release.json");

fn release() -> Document {
    let request: Value = serde_json::from_str(REQUEST).unwrap();
    let mut doc = Document::new("ST", "ST-001").unwrap();
    for cmd in request["ops"].as_array().unwrap() {
        doc.apply(serde_json::from_value(cmd.clone()).unwrap())
            .unwrap();
    }
    doc
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut buf = String::new();
    zip.by_name(name).unwrap().read_to_string(&mut buf).unwrap();
    Xml::parse(&buf).unwrap();
    buf
}

fn values(source: &str, tag: &str, attr: &str) -> Vec<String> {
    Xml::parse(source)
        .unwrap()
        .descendants()
        .filter(|n| n.has_tag_name(tag))
        .filter_map(|n| {
            n.attributes()
                .find(|a| a.name() == attr)
                .map(|a| a.value().to_owned())
        })
        .collect()
}

#[test]
fn st_release_is_repeatable_and_keeps_real_word_fields() {
    let doc = release();
    let exporter = DocxExporter::new("ST", TEMPLATE).unwrap();
    let bytes = exporter.export(&doc).unwrap();
    let md = markdown::encode(&doc).unwrap();
    assert_eq!(bytes, exporter.export_markdown(&doc, &md).unwrap());
    assert!(
        bytes == exporter.export(&doc).unwrap(),
        "different bytes for identical ST"
    );
    let body = part(&bytes, "word/document.xml");
    for expected in [
        doc.title(),
        doc.purpose(),
        doc.scope(),
        "4.1 Сверка",
        "Сверить состав комплекта с ведомостью.",
        "Первый выпуск",
        "Проверяющий стенда",
        "TEST-001",
        "УТВЕРЖДЕНО",
    ] {
        assert_eq!(body.matches(expected).count(), 1, "{expected}");
    }
    assert!(body.contains("Heading3"));
    let fields = Xml::parse(&body).unwrap();
    let toc = fields
        .descendants()
        .find(|n| n.has_tag_name("instrText"))
        .unwrap()
        .text()
        .unwrap();
    for flag in ["TOC", r#"\o "1-3""#, r"\h", r"\u", r"\z"] {
        assert!(toc.contains(flag), "{toc}");
    }
    assert_eq!(values(&body, "pgSz", "w"), ["11906"]);
    assert_eq!(values(&body, "pgSz", "h"), ["16838"]);
    assert_eq!(values(&body, "pgMar", "top"), ["1984"]);
    for edge in ["bottom", "left", "right"] {
        assert_eq!(values(&body, "pgMar", edge), ["1134"]);
    }
    assert!(
        values(&body, "gridCol", "w")
            .ends_with(&["1343", "901", "2063", "2109", "3849"].map(String::from))
    );
    assert_eq!(values(&body, "trHeight", "val"), ["255", "368"]);
    assert_eq!(
        values(&body, "br", "type")
            .iter()
            .filter(|v| *v == "page")
            .count(),
        2
    );
    assert!(body.contains("pageBreakBefore"));
    assert!(values(&body, "sz", "val").iter().any(|v| v == "44"));
    let header = part(&bytes, "word/header1.xml");
    assert_eq!(values(&header, "gridSpan", "val"), ["2", "3"]);
    assert_eq!(
        values(&header, "gridCol", "w"),
        ["3679", "2319", "1440", "1377", "1451"]
    );
    assert!(values(&header, "gridCol", "type").is_empty());
    assert!(header.contains("27.12.2026"));
    assert!(header.contains("ST-001"));
    assert!(header.contains(">PAGE<") && header.contains(">NUMPAGES<"));
    let footer = part(&bytes, "word/footer1.xml");
    assert!(footer.contains("НЕКОНТРОЛИРУЕМЫМИ"));
    let styles = part(&bytes, "word/styles.xml");
    for expected in ["Roboto", "Heading5", "TOC3", r#"w:val="18""#] {
        assert!(styles.contains(expected));
    }
    let rels = part(&bytes, "word/_rels/document.xml.rels");
    for target in ["header1.xml", "footer1.xml", "styles.xml", "numbering.xml"] {
        assert!(rels.contains(target));
    }
}

#[test]
fn cleared_fields_are_visible_in_word_before_and_after_reopening() {
    let mut doc = release();
    for key in [
        "meta.title",
        "meta.department",
        "meta.approver",
        "meta.protocol",
        "meta.footer_text",
        "body.purpose",
        "body.scope",
    ] {
        doc.apply(Command::Set {
            field: key.into(),
            value: json!(""),
        })
        .unwrap();
    }
    let profile = DocxExporter::new("ST", TEMPLATE).unwrap();
    let saved = markdown::encode(&doc).unwrap();
    let reopened = markdown::decode(&saved).unwrap();
    assert_eq!(doc, reopened);
    let bytes = profile.export(&doc).unwrap();
    assert_eq!(bytes, profile.export(&reopened).unwrap());
    let body = part(&bytes, "word/document.xml");
    let header = part(&bytes, "word/header1.xml");
    let footer = part(&bytes, "word/footer1.xml");
    for xml in [&body, &header, &footer] {
        assert!(!xml.contains("gendoc:empty"));
    }
    for expected in ["Полное название документа", "ФИО утверждающего"]
    {
        assert!(
            body.contains(expected) && header.contains(expected),
            "{expected}"
        );
    }
    for expected in [
        "Опишите цель документа",
        "Где и к кому применяется",
        document_core::field_hint("meta.protocol"),
    ] {
        assert!(body.contains(expected), "{expected}");
    }
    assert!(header.contains(document_core::field_hint("meta.department")));
    assert!(footer.contains(document_core::field_hint("meta.footer_text")));
    assert!(reopened.missing().contains(&"meta.approver"));
    assert!(reopened.meta("approver").is_empty());
}

#[test]
fn empty_log_appendix_and_links_print_examples_without_creating_data() {
    let doc = Document::new("ST", "ST-001").unwrap();
    let exporter = DocxExporter::new("ST", TEMPLATE).unwrap();
    let bytes = exporter.export(&doc).unwrap();
    let body = part(&bytes, "word/document.xml");
    let text = paragraphs(&body);
    for (expected, count) in [
        ("ФИО", 2),
        ("Номер (авто)", 1),
        (document_core::field_hint("body.change_log"), 1),
        ("Приложение 1", 1),
        (document_core::field_hint("body.appendices"), 1),
        (document_core::field_hint("appendix.body"), 1),
        ("Термин — Определение", 1),
        (document_core::field_hint("body.parent_document"), 1),
        (document_core::field_hint("body.related_documents"), 1),
    ] {
        assert_eq!(
            text.iter().filter(|s| *s == expected).count(),
            count,
            "{expected}"
        );
    }
    let xml = Xml::parse(&body).unwrap();
    let date = xml
        .descendants()
        .find(|n| n.has_tag_name("t") && n.text() == Some(document_core::field_hint("date")))
        .unwrap();
    let run = date.parent().unwrap();
    assert!(run.descendants().any(|n| {
        n.has_tag_name("sz")
            && n.attributes()
                .any(|a| a.name() == "val" && a.value() == "16")
    }));
    let saved = markdown::decode(&markdown::encode_for_word(&doc).unwrap()).unwrap();
    assert_eq!(saved, doc);
    assert_eq!(bytes, exporter.export(&saved).unwrap());
}

#[test]
fn exported_snapshot_tracks_unsaved_text_and_escapes_xml() {
    let mut doc = release();
    let exporter = DocxExporter::new("ST", TEMPLATE).unwrap();
    let saved = markdown::encode(&doc).unwrap();
    doc.apply(Command::Set {
        field: "body.purpose".into(),
        value: json!("Новое & иное > старого"),
    })
    .unwrap();
    let preview = part(&exporter.export(&doc).unwrap(), "word/document.xml");
    let disk = part(
        &exporter.export(&markdown::decode(&saved).unwrap()).unwrap(),
        "word/document.xml",
    );
    assert!(preview.contains("Новое &amp; иное"));
    assert!(!disk.contains("Новое"));
    assert!(disk.contains("Проверить комплектность"));
}

#[test]
fn template_profile_cannot_be_substituted_silently() {
    assert!(DocxExporter::new("ST", "no yaml").is_err());
    assert!(DocxExporter::new("ST", &TEMPLATE.replace("ST", "BP")).is_err());
    assert!(
        DocxExporter::new(
            "ST",
            &format!("{TEMPLATE}\n<% tp.file.include(\"[[Shield_ST]]\") %>")
        )
        .is_err()
    );
    assert!(
        DocxExporter::new("ST", TEMPLATE)
            .unwrap()
            .export(&Document::new("BP", "BP-001").unwrap())
            .is_err()
    );
}

#[test]
fn reference_markdown_yields_the_same_ordered_paragraphs_and_parts() {
    let source = include_str!("../../../../Migration/fixtures/reference/ST-001.md");
    let doc = markdown::decode(source).unwrap();
    let exporter = DocxExporter::new("ST", TEMPLATE).unwrap();
    let bytes = exporter.export_markdown(&doc, source).unwrap();
    let projected = exporter.export(&doc).unwrap();
    let mut package = ZipArchive::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(package.len(), 8);
    for name in [
        "[Content_Types].xml",
        "_rels/.rels",
        "word/_rels/document.xml.rels",
        "word/styles.xml",
        "word/numbering.xml",
    ] {
        assert!(package.by_name(name).is_ok(), "{name}");
    }
    let expected: std::collections::BTreeMap<String, Vec<String>> =
        serde_json::from_str(include_str!("reference-paragraphs.json")).unwrap();
    for (name, mut expected) in expected {
        let xml = part(&bytes, &name);
        let actual = paragraphs(&xml);
        assert_eq!(actual, expected, "{name}");
        // The original file predates the hint marker. Exporting it from the
        // editor should add exactly one hint under each empty section.
        if name == "word/document.xml" {
            for number in 4..=8 {
                let heading = format!("{number} ");
                let pos = expected
                    .iter()
                    .position(|t| t.starts_with(&heading))
                    .unwrap();
                expected.insert(pos + 1, "Опишите содержание раздела".into());
            }
        }
        assert_eq!(paragraphs(&part(&projected, &name)), expected, "{name}");
    }
    assert_eq!(markdown::encode(&doc).unwrap(), source);
}

fn paragraphs(xml: &str) -> Vec<String> {
    Xml::parse(xml)
        .unwrap()
        .descendants()
        .filter(|n| n.has_tag_name("p"))
        .map(|p| {
            p.descendants()
                .filter(|n| n.has_tag_name("t"))
                .filter_map(|n| n.text())
                .collect()
        })
        .collect()
}

#[test]
fn seven_types_keep_their_own_starters_links_and_numbered_appendices() {
    let request: Value = serde_json::from_str(REQUEST).unwrap();
    for &kind in document_core::TYPES {
        let mut doc = Document::new(kind, &format!("{kind}-001")).unwrap();
        for cmd in request["ops"].as_array().unwrap() {
            doc.apply(serde_json::from_value(cmd.clone()).unwrap())
                .unwrap();
        }
        for command in [
            json!({"op":"set", "field":"body.primary_training", "value":"До начала работ"}),
            json!({"op":"set", "field":"body.recurrent_training", "value":"Ежегодно"}),
            json!({"op":"set", "field":"body.parent_document", "value":"BASE-01"}),
            json!({"op":"add", "field":"body.related_documents", "value":"DOC-02"}),
            json!({"op":"add", "field":"body.appendices", "value":{
                "title":"Образец", "body":"Перед заполнением", "tables":[
                    {"title":"Форма", "body":"| Позиция | Отметка |\n|---|---|\n| Датчик | Готов |"}
                ]
            }}),
            json!({"op":"add", "field":"body.appendices", "value":{
                "title":"Результаты", "tables":[
                    {"title":"Проверки", "body":"| A | B | C | D | E |\n|---|---|---|---|---|\n| 1 | 2 | 3 | 4 | 5 |"}
                ]
            }}),
        ] {
            doc.apply(serde_json::from_value(command).unwrap()).unwrap();
        }
        let profile = DocxExporter::new(kind, TEMPLATE).unwrap();
        let package = profile
            .export(&doc)
            .unwrap_or_else(|e| panic!("{kind}: {e}"));
        let xml = part(&package, "word/document.xml");
        let text = paragraphs(&xml);
        for key in [
            "body.terms",
            "body.parent_document",
            "body.related_documents",
            "body.change_log",
            "body.appendices",
        ] {
            let hint = document_core::field_hint(key);
            assert!(!text.iter().any(|t| t.contains(hint)), "{kind}: {hint}");
        }
        assert!(!text.iter().any(|t| t == "ФИО"));
        for section in doc.sections() {
            let item = format!("{} {}", section.number, section.title);
            assert!(text.contains(&item), "{kind}: {item}");
        }
        for expected in [
            "До начала работ",
            "Ежегодно",
            "BASE-01",
            "DOC-02",
            "Приложение 1",
            "Образец",
            "Перед заполнением",
            "Таблица 1: Форма",
            "Датчик",
            "Готов",
            "Приложение 2",
            "Результаты",
            "Таблица 2: Проверки",
        ] {
            assert_eq!(
                text.iter().filter(|s| *s == expected).count(),
                1,
                "{kind}: {expected}"
            );
        }
        // Only the revision table uses those heights, not the five-column appendix.
        assert_eq!(values(&xml, "trHeight", "val"), ["255", "368"]);
        let expected = 4 + match kind {
            "PM" => 2,
            "WM" => 1,
            _ => 0,
        };
        assert_eq!(
            Xml::parse(&xml)
                .unwrap()
                .descendants()
                .filter(|n| n.has_tag_name("tbl"))
                .count(),
            expected,
            "{kind}"
        );
        match kind {
            "PM" => {
                for s in ["graph TD", "Старт", "Финиш", "Роль А", "Целевое значение"]
                {
                    assert!(xml.contains(s), "{s}");
                }
            }
            "WM" => {
                assert!(xml.contains("Меры защиты / СИЗ"));
                assert_eq!(xml.matches('☐').count(), 2);
            }
            _ => {}
        }
        assert!(part(&package, "word/header1.xml").contains(doc.doc_id()));
    }
}

#[test]
fn only_matching_profiles_can_supply_an_approval_role_and_basis_never_inherits_one() {
    for &kind in document_core::TYPES {
        let mut doc = Document::new(kind, "DOC-001").unwrap();
        let profile = DocxExporter::new(kind, TEMPLATE).unwrap();
        assert_eq!(profile.uses_template(), kind == "ST");
        doc.apply(Command::Set {
            field: "meta.approver_role".into(),
            value: json!(""),
        })
        .unwrap();
        assert_eq!(profile.has_approval(&doc), kind == "ST");
        let matching = DocxExporter::new(kind, &TEMPLATE.replace("ST", kind)).unwrap();
        assert_eq!(matching.has_approval(&doc), kind != "Basis");
        let xml = part(&matching.export(&doc).unwrap(), "word/document.xml");
        assert_eq!(xml.contains("УТВЕРЖДЕНО"), kind != "Basis");
        assert_eq!(xml.contains("Проверяющий"), kind != "Basis");
        doc.apply(Command::Set {
            field: "meta.approver_role".into(),
            value: json!("Руководитель проекта"),
        })
        .unwrap();
        let xml = part(&matching.export(&doc).unwrap(), "word/document.xml");
        assert!(xml.contains("Руководитель проекта"));
        assert!(!xml.contains("Проверяющий"));
    }
}

#[test]
fn nested_lists_and_code_are_separate_word_paragraphs_and_wikilinks_keep_both_parts() {
    let mut doc = release();
    doc.apply(Command::Edit {
        id:"s4".into(),
        value: json!({"body":"1. Подготовка\n   - Контроль\n   - Проверка\n2. Сборка\n\n> Статус [[DOC-01|Протокол]]\n\n- [x] Выполнено\n\nПараметр `QF1`\n\n```mermaid\ngraph TD\n    A --> B\n```"}),
    }).unwrap();
    let xml = part(
        &DocxExporter::new("ST", TEMPLATE)
            .unwrap()
            .export(&doc)
            .unwrap(),
        "word/document.xml",
    );
    let text = paragraphs(&xml);
    for expected in [
        "Подготовка",
        "Контроль",
        "Проверка",
        "Сборка",
        "Статус DOC-01|Протокол",
        "☒ Выполнено",
        "Параметр QF1",
        "graph TD    A --> B",
    ] {
        assert!(text.iter().any(|t| t == expected), "{expected} in {text:?}");
    }
    assert_eq!(values(&xml, "shd", "fill"), ["F0F0F0", "F0F0F0"]);
    assert!(
        values(&xml, "numId", "val")
            .windows(4)
            .any(|ids| ids == ["3", "2", "2", "3"])
    );
}

#[test]
fn grid_tables_are_editable_and_examples_in_fences_stay_code() {
    let mut doc = release();
    let grid = "+--------+--------+\n| Канал  | Модуль |\n+========+========+\n| **AI** | Вход   |\n|        | 4–20   |\n+--------+--------+";
    let raw = format!("{grid}\n\n```text\n{grid}\n```");
    doc.apply(Command::Edit {
        id: "s4".into(),
        value: json!({"body":raw}),
    })
    .unwrap();
    let xml = part(
        &DocxExporter::new("ST", TEMPLATE)
            .unwrap()
            .export(&doc)
            .unwrap(),
        "word/document.xml",
    );
    let parsed = Xml::parse(&xml).unwrap();
    let cells: Vec<String> = parsed
        .descendants()
        .filter(|n| n.has_tag_name("tc"))
        .map(|c| {
            c.descendants()
                .filter(|n| n.has_tag_name("t"))
                .filter_map(|n| n.text())
                .collect()
        })
        .collect();
    assert!(
        cells
            .windows(4)
            .any(|s| s == ["Канал", "Модуль", "AI", "Вход4–20"]),
        "{cells:?}"
    );
    assert_eq!(xml.matches("+========+========+").count(), 1);
    assert!(markdown::encode(&doc).unwrap().contains(&raw));
}

const RICH: &str = include_str!("../../../../Migration/fixtures/rich-release.json");
const LOGO: &[u8] = include_bytes!("../../../../Assets/Burservis_B.png");

fn rich() -> Document {
    let request: Value = serde_json::from_str(RICH).unwrap();
    let mut doc = Document::new("ST", "ST-IMG").unwrap();
    for op in request["ops"].as_array().unwrap() {
        doc.apply(serde_json::from_value(op.clone()).unwrap())
            .unwrap();
    }
    doc
}

#[test]
fn rich_release_embeds_unique_pictures_merges_and_clickable_links() {
    let doc = rich();
    let md = markdown::encode(&doc).unwrap();
    assert_eq!(markdown::decode(&md).unwrap(), doc);
    let source =
        format!("{TEMPLATE}\n<% tp.file.cursor(4) %>\n<% tp.file.include(\"[[Shield_ST]]\") %>");
    let resolved = word::resolve_template(&source, |key| {
        assert_eq!(key, "ST");
        Ok("> [!shield] Нормативный текст".to_owned())
    })
    .unwrap();
    assert!(!resolved.contains("tp.file."));
    let mut profile = DocxExporter::new("ST", &resolved).unwrap();
    assert!(profile.export(&doc).is_err());
    let mut calls = 0;
    profile
        .load_images(&md, |path| {
            assert_eq!(path, "media/Burservis_B.png");
            calls += 1;
            Ok(LOGO.to_vec())
        })
        .unwrap();
    assert_eq!(calls, 1);
    let bytes = profile.export(&doc).unwrap();
    let second = profile.export(&doc).unwrap();
    assert!(bytes == second);
    let body = part(&bytes, "word/document.xml");
    assert_eq!(values(&body, "docPr", "id"), ["1", "2"]);
    assert_eq!(values(&body, "blip", "embed"), ["rIdImage1", "rIdImage1"]);
    assert_eq!(values(&body, "gridSpan", "val"), ["2"]);
    assert_eq!(values(&body, "vMerge", "val"), ["restart", "continue"]);
    assert_eq!(values(&body, "hyperlink", "id"), ["rIdLink1", "rIdLink2"]);
    assert!(body.contains("2E75B5") && body.contains("F5F5F5"));
    assert!(body.contains("<w:strike"));
    assert!(paragraphs(&body).contains(&"АБ".to_owned()));
    let rels = part(&bytes, "word/_rels/document.xml.rels");
    let targets = values(&rels, "Relationship", "Target");
    for expected in [
        "https://example.org/a?x=3&y=4",
        "https://example.org/b",
        "media/rIdImage1.png",
    ] {
        assert!(targets.iter().any(|t| t == expected), "{targets:?}");
    }
    let content_types = part(&bytes, "[Content_Types].xml");
    assert!(content_types.contains("image/png"));
    let mut zip = ZipArchive::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(zip.len(), 9);
    let mut picture = vec![];
    zip.by_name("word/media/rIdImage1.png")
        .unwrap()
        .read_to_end(&mut picture)
        .unwrap();
    assert_eq!(picture, LOGO);
}

#[test]
fn reject_unsupported_includes_and_corrupt_media_without_opening_arbitrary_files() {
    for name in ["../../secrets", "A/B", "ST.md", ""] {
        let template = format!("<% tp.file.include(\"[[Shield_{name}]]\") %>");
        assert!(word::resolve_template(&template, |_| panic!("unexpected lookup")).is_err());
    }
    let mut exporter = DocxExporter::new("ST", TEMPLATE).unwrap();
    let md = markdown::encode(&rich()).unwrap();
    assert!(
        exporter
            .load_images(&md, |_| Ok(LOGO[..100].to_vec()))
            .is_err()
    );
    exporter
        .load_images(
            "---\nx: ![yaml](y.png)\n---\n\n```\n![code](x.png)\n```\n",
            |_| panic!("literal example"),
        )
        .unwrap();
}

#[test]
fn links_outside_supported_schemes_stay_text_and_broken_grids_stay_visible() {
    let mut doc = release();
    let raw = "[Подпись](file:///c:/hidden)\n\n+---+---+\n| сломано |\n+---+---+";
    doc.apply(Command::Edit {
        id: "s4".into(),
        value: json!({"body":raw}),
    })
    .unwrap();
    let bytes = DocxExporter::new("ST", TEMPLATE)
        .unwrap()
        .export(&doc)
        .unwrap();
    let body = part(&bytes, "word/document.xml");
    assert!(body.contains("Подпись") && body.contains("сломано"));
    assert!(values(&body, "hyperlink", "id").is_empty());
    assert!(!part(&bytes, "word/_rels/document.xml.rels").contains("hidden"));
}

#[test]
fn matching_raci_and_jsa_profiles_set_monospace_only_on_recognised_tables() {
    let mut doc = release();
    for (id, title) in [("s4", "RACI"), ("s5", "Матрица рисков"), ("s6", "KPI")] {
        doc.apply(Command::Edit { id:id.into(), value:json!({"title":title,"body":format!("| {title} | Роль |\n|---|---|\n| Контроль | Исполнитель |")}) }).unwrap();
    }
    let xml = part(
        &DocxExporter::new("ST", &format!("{TEMPLATE}\nRACI JSA"))
            .unwrap()
            .export(&doc)
            .unwrap(),
        "word/document.xml",
    );
    let tables = Xml::parse(&xml).unwrap();
    let is_mono: Vec<_> = tables
        .descendants()
        .filter(|n| n.has_tag_name("tbl"))
        .map(|t| {
            t.descendants().any(|n| {
                n.has_tag_name("rFonts") && n.attributes().any(|a| a.value() == "Consolas")
            })
        })
        .collect();
    assert_eq!(is_mono, [false, true, true, false, false]);
}

#[test]
fn normal_style_and_header_offsets_match_the_reference_page_geometry() {
    let mut source = release();
    source
        .apply(
            serde_json::from_value(
                json!({"op":"add","field":"body.appendices","value":{"title":"Форма"}}),
            )
            .unwrap(),
        )
        .unwrap();
    let exporter = DocxExporter::new("ST", TEMPLATE).unwrap();
    let bytes = exporter.export(&source).unwrap();
    let body = part(&bytes, "word/document.xml");
    for edge in ["header", "footer"] {
        assert_eq!(values(&body, "pgMar", edge), ["720"]);
    }
    let xml = Xml::parse(&body).unwrap();
    let first_cell = xml
        .descendants()
        .find(|n| n.has_tag_name("tc") && n.descendants().any(|t| t.text() == Some("Дата ред.")))
        .unwrap();
    assert!(
        first_cell
            .descendants()
            .flat_map(|n| n.attributes())
            .any(|a| a.name() == "before" && a.value() == "240")
    );
    let appendix = xml
        .descendants()
        .find(|n| n.has_tag_name("p") && n.descendants().any(|t| t.text() == Some("Приложение 1")));
    assert!(
        appendix
            .unwrap()
            .descendants()
            .flat_map(|n| n.attributes())
            .all(|a| a.name() != "before")
    );
    let styles = part(&bytes, "word/styles.xml");
    assert_eq!(
        values(&styles, "style", "styleId"),
        [
            "Normal", "Heading1", "Heading2", "Heading3", "Heading4", "Heading5", "TOC1", "TOC2",
            "TOC3"
        ]
    );
    assert_eq!(values(&styles, "style", "default"), ["true"]);
    assert_eq!(values(&styles, "rFonts", "ascii"), ["Roboto"; 9]);
    assert_eq!(values(&styles, "sz", "val"), ["18"; 9]);
    assert_eq!(values(&styles, "spacing", "line"), ["276"; 9]);
    assert!(!styles.contains("docDefaults"));
}

fn with_body(body: &str) -> Document {
    let mut doc = release();
    doc.apply(Command::Edit {
        id: "s4".into(),
        value: json!({"body": body}),
    })
    .unwrap();
    doc
}

#[test]
fn mermaid_projects_russian_diagrams_and_keeps_source_on_failure() {
    let code = "```mermaid\ngraph TD\n    Start([Старт]) --> Step1[Шаг 1]\n    Step1 --> End([Финиш])\n```\n\n```mermaid\nsequenceDiagram\n    A->>B: Запрос\n    B-->>A: Ответ\n```\n\n```mermaid\notherDiagram\nЧерновик диаграммы\n```";
    let doc = with_body(code);
    let source = markdown::encode(&doc).unwrap();
    let exporter = DocxExporter::new("ST", TEMPLATE).unwrap();
    let bytes = exporter.export(&doc).unwrap();
    assert!(bytes == exporter.export(&doc).unwrap());
    assert!(source.contains(code));
    assert_eq!(markdown::encode(&doc).unwrap(), source);
    let xml = part(&bytes, "word/document.xml");
    assert_eq!(values(&xml, "docPr", "id"), ["1", "2"]);
    assert_eq!(xml.matches("<w:vanish").count(), 2);
    let parsed = Xml::parse(&xml).unwrap();
    let fallback = parsed
        .descendants()
        .find(|t| t.text() == Some("Черновик диаграммы"))
        .unwrap();
    assert!(
        !fallback
            .ancestors()
            .find(|p| p.has_tag_name("p"))
            .unwrap()
            .descendants()
            .any(|r| r.has_tag_name("vanish"))
    );
    let mut zip = ZipArchive::new(Cursor::new(&bytes)).unwrap();
    for n in 1..=2 {
        let mut png = Vec::new();
        zip.by_name(&format!("word/media/rIdImage{n}.png"))
            .unwrap()
            .read_to_end(&mut png)
            .unwrap();
        let image = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
        let (w, h) = image.info().size();
        assert!((50..=1241).contains(&w) && (50..=1641).contains(&h));
    }
}

#[test]
fn internal_links_resolve_forward_to_numbered_headings_without_external_relationships() {
    let doc = with_body("[Вперёд](#41-сверка) и [название](#сверка), [пропуск](#неизвестно).");
    let bytes = DocxExporter::new("ST", TEMPLATE)
        .unwrap()
        .export(&doc)
        .unwrap();
    let xml = part(&bytes, "word/document.xml");
    let targets = values(&xml, "bookmarkStart", "name");
    assert_eq!(targets.len(), 1);
    assert_eq!(
        values(&xml, "hyperlink", "anchor"),
        [targets[0].clone(), targets[0].clone()]
    );
    assert_eq!(
        values(&xml, "bookmarkStart", "id"),
        values(&xml, "bookmarkEnd", "id")
    );
    assert!(xml.contains("пропуск"));
    assert!(!part(&bytes, "word/_rels/document.xml.rels").contains("/hyperlink"));
}

#[test]
fn list_numbers_restart_at_markdown_start_and_table_headings_repeat() {
    let doc = with_body(
        "3. Пуск\n   - Контур\n\n     7. Шаг\n4. Опыт\n\nПауза\n\n1. Повтор\n\n| Канал | Значение |\n|---|---|\n| AI | 12 |\n| DI | 1 |",
    );
    let bytes = DocxExporter::new("ST", TEMPLATE)
        .unwrap()
        .export(&doc)
        .unwrap();
    let xml = part(&bytes, "word/document.xml");
    assert!(
        values(&xml, "ilvl", "val")
            .windows(5)
            .any(|s| s == ["0", "1", "2", "0", "0"])
    );
    assert!(
        values(&xml, "numId", "val")
            .windows(5)
            .any(|s| s == ["3", "2", "4", "3", "5"])
    );
    let numbering = part(&bytes, "word/numbering.xml");
    assert_eq!(values(&numbering, "startOverride", "val"), ["3", "7"]);
    assert!(
        values(&numbering, "lvlText", "val")
            .iter()
            .any(|s| s == "%3.")
    );
    assert_eq!(xml.matches("<w:tblHeader").count(), 2); // data and revision tables
    assert!(!part(&bytes, "word/header1.xml").contains("<w:tblHeader"));
}
