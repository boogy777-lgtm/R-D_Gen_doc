use document_core::{Command, Document};
use editor::WordExporter;
use roxmltree::Document as Xml;
use serde_json::{Value, json};
use std::io::{Cursor, Read};
use word::StExporter;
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
    let exporter = StExporter::new(TEMPLATE).unwrap();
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
    let exporter = StExporter::new(TEMPLATE).unwrap();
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
    assert!(StExporter::new("no yaml").is_err());
    assert!(StExporter::new(&TEMPLATE.replace("ST", "BP")).is_err());
    assert!(
        StExporter::new(&format!(
            "{TEMPLATE}\n<% tp.file.include(\"[[Shield_ST]]\") %>"
        ))
        .is_err()
    );
    assert!(
        StExporter::new(TEMPLATE)
            .unwrap()
            .export(&Document::new("BP", "BP-001").unwrap())
            .is_err()
    );
}

#[test]
fn csharp_markdown_yields_the_same_ordered_paragraphs_and_parts() {
    let source = include_str!("../../../../Migration/fixtures/csharp/ST-001.md");
    let doc = markdown::decode(source).unwrap();
    let bytes = StExporter::new(TEMPLATE).unwrap().export(&doc).unwrap();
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
        let document = Xml::parse(&xml).unwrap();
        let actual: Vec<String> = document
            .descendants()
            .filter(|n| n.has_tag_name("p"))
            .map(|p| {
                p.descendants()
                    .filter(|n| n.has_tag_name("t"))
                    .filter_map(|n| n.text())
                    .collect()
            })
            .collect();
        assert_eq!(actual, expected, "{name}");
    }
}
