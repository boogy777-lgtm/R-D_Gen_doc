use document_core::Document;
use editor::WordExporter;
use roxmltree::Document as Xml;
use serde_json::json;
use std::io::{Cursor, Read};
use word::DocxExporter;
use zip::ZipArchive;

#[test]
fn escaped_lri_columns_survive_edits_markdown_and_docx() {
    // Same punctuation as C# MarkdownCompatibilityTests.KeepAuthorsAndAppendixContentAcrossRepeatedSaves.
    let mut doc = Document::new("ST", "ST-010").unwrap();
    for op in [
        json!({"op":"revision.append","value":{"date":"11.12.2026","author":"Иванов","reviewer":"А","description":"Узел_1 | Узел_2"}}),
        json!({"op":"revision.append","value":{"date":"27.12.2026","author":"Петров","reviewer":"Б","description":"Дата ред. исправлена"}}),
        json!({"op":"revision.edit","revision":"2","value":{"reviewer":"Б | В","description":"Контроль | Приёмка"}}),
    ] {
        doc.apply(serde_json::from_value(op).unwrap()).unwrap();
        let text = markdown::encode(&doc).unwrap();
        assert!(text.contains(r"Узел\_1 \| Узел\_2"));
        let loaded = markdown::decode(&text).unwrap();
        assert_eq!(doc, loaded);
        doc = loaded;
    }
    assert!(!doc.missing().contains(&"body.change_log"));
    let profile = DocxExporter::new(
        "ST",
        include_str!("../../../../Migration/fixtures/T_Стандарт.md"),
    )
    .unwrap();
    let mut zip = ZipArchive::new(Cursor::new(profile.export(&doc).unwrap())).unwrap();
    let mut body = String::new();
    zip.by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut body)
        .unwrap();
    let xml = Xml::parse(&body).unwrap();
    let rows: Vec<_> = xml
        .descendants()
        .filter(|n| n.has_tag_name("tr"))
        .map(|row| {
            row.children()
                .filter(|n| n.has_tag_name("tc"))
                .map(|cell| {
                    cell.descendants()
                        .filter(|n| n.has_tag_name("t"))
                        .filter_map(|n| n.text())
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        rows.iter()
            .any(|r| r == &["11.12.2026", "1", "Иванов", "А", "Узел_1 | Узел_2"])
    );
    assert!(
        rows.iter()
            .any(|r| r == &["27.12.2026", "2", "Петров", "Б | В", "Контроль | Приёмка"])
    );
}

#[test]
fn explicit_breaks_in_revision_and_footer_are_word_breaks_and_not_html() {
    let mut doc = Document::new("ST", "ST-033").unwrap();
    let description = "4.1 | C:\\new\r\n\r\nТекст <br> и \\<br>\nПричина";
    let footer = "Экземпляр 1\n\nНапечатано\r\n29.12.2026";
    for op in [
        json!({"op":"revision.append","value":{"date":"29.12.2026","author":"Автор","reviewer":"Эксперт","description":description}}),
        json!({"op":"set","field":"meta.footer_text","value":footer}),
    ] {
        doc.apply(serde_json::from_value(op).unwrap()).unwrap();
    }
    let doc = markdown::decode(&markdown::encode(&doc).unwrap()).unwrap();
    let profile = DocxExporter::new(
        "ST",
        include_str!("../../../../Migration/fixtures/T_Стандарт.md"),
    )
    .unwrap();
    let mut zip = ZipArchive::new(Cursor::new(profile.export(&doc).unwrap())).unwrap();
    for (name, value) in [
        ("word/document.xml", description),
        ("word/footer1.xml", footer),
    ] {
        let mut body = String::new();
        zip.by_name(name)
            .unwrap()
            .read_to_string(&mut body)
            .unwrap();
        let xml = Xml::parse(&body).unwrap();
        let expected = value.replace("\r\n", "\n");
        assert!(
            xml.descendants().filter(|n| n.has_tag_name("p")).any(|p| {
                let text: String = p
                    .descendants()
                    .filter_map(|n| {
                        if n.has_tag_name("br") {
                            Some("\n")
                        } else if n.has_tag_name("t") {
                            n.text()
                        } else {
                            None
                        }
                    })
                    .collect();
                text == expected
            }),
            "{name} lacks {expected:?}"
        );
    }
}
