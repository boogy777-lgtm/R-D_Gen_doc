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
fn csharp_markdown_yields_the_same_ordered_paragraphs_and_parts() {
    let source = include_str!("../../../../Migration/fixtures/csharp/ST-001.md");
    let doc = markdown::decode(source).unwrap();
    let bytes = DocxExporter::new("ST", TEMPLATE)
        .unwrap()
        .export(&doc)
        .unwrap();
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
        serde_json::from_str(include_str!("csharp-paragraphs.json")).unwrap();
    for (name, expected) in expected {
        let xml = part(&bytes, &name);
        let actual = paragraphs(&xml);
        assert_eq!(actual, expected, "{name}");
    }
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
