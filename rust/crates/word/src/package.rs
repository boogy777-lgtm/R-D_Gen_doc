//! Narrow adapter for docx-rs 0.4.22 serialization defects. Keep the builder
//! responsible for parts, escaping, content types and relationships. Pack the eight parts of the C# profile.
//! Parse only generated XML. Copy leaf ranges verbatim, including user text.
use roxmltree::{Document, Node};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

pub fn pack(xml: docx_rs::XMLDocx) -> Result<Vec<u8>, String> {
    let ([header], [footer]) = (xml.headers.as_slice(), xml.footers.as_slice()) else {
        return Err("Expected one header and footer".into());
    };
    let parts = [
        ("[Content_Types].xml", &xml.content_type),
        ("_rels/.rels", &xml.rels),
        ("word/_rels/document.xml.rels", &xml.document_rels),
        ("word/document.xml", &xml.document),
        ("word/styles.xml", &xml.styles),
        ("word/numbering.xml", &xml.numberings),
        ("word/header1.xml", header),
        ("word/footer1.xml", footer),
    ];
    let mut buffer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, part) in parts {
        let source = std::str::from_utf8(part).map_err(|e| e.to_string())?;
        let root = Document::parse(source).map_err(|e| e.to_string())?;
        let mut out = String::with_capacity(source.len());
        let node = root.root_element();
        out.push_str(&source[..node.range().start]);
        emit(node, source, &mut out);
        Document::parse(&out).map_err(|e| e.to_string())?;
        buffer
            .start_file(name, SimpleFileOptions::default())
            .map_err(|e| e.to_string())?;
        buffer
            .write_all(out.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    Ok(buffer.finish().map_err(|e| e.to_string())?.into_inner())
}

fn emit(node: Node<'_, '_>, source: &str, out: &mut String) {
    let name = node.tag_name().name();
    // The converter creates neither media nor comments. Omit their default
    // references along with generated application metadata and empty parts.
    let keep = match name {
        "Relationship" => matches!(
            node.attribute("Target"),
            Some(
                "word/document.xml"
                    | "styles.xml"
                    | "numbering.xml"
                    | "header1.xml"
                    | "footer1.xml"
            )
        ),
        "Override" => matches!(
            node.attribute("PartName"),
            Some(
                "/word/document.xml"
                    | "/word/styles.xml"
                    | "/word/numbering.xml"
                    | "/word/header1.xml"
                    | "/word/footer1.xml"
            )
        ),
        "Default" => matches!(node.attribute("Extension"), Some("rels" | "xml")),
        _ => true,
    };
    if !keep {
        return;
    }
    if name == "gridCol"
        && let Some(attr) = node.attributes().find(|a| a.name() == "type")
    {
        out.push_str(&source[node.range().start..attr.range().start]);
        out.push_str(&source[attr.range().end..node.range().end]);
        return;
    }
    let (Some(first), Some(last)) = (node.first_element_child(), node.last_element_child()) else {
        out.push_str(&source[node.range()]);
        return;
    };
    out.push_str(&source[node.range().start..first.range().start]);
    let order: &[&str] = match name {
        "numPr" => &["ilvl", "numId"],
        "sectPr" => &[
            "headerReference",
            "footerReference",
            "pgSz",
            "pgMar",
            "cols",
        ],
        "style" => &["name", "basedOn", "next", "qFormat", "pPr", "rPr"],
        "pPr" => &[
            "pStyle",
            "keepNext",
            "pageBreakBefore",
            "numPr",
            "pBdr",
            "shd",
            "spacing",
            "ind",
            "jc",
            "outlineLvl",
            "rPr",
        ],
        "rPr" => &[
            "rStyle", "rFonts", "b", "bCs", "i", "iCs", "color", "sz", "szCs", "u", "shd",
        ],
        "tblPr" => &["tblW", "jc", "tblInd", "tblBorders"],
        _ => &[],
    };
    let children = node.children().filter(Node::is_element);
    if order.is_empty() {
        for child in children {
            emit(child, source, out);
        }
    } else {
        let mut props: Vec<_> = children
            .filter(|c| {
                // docx-rs inserts an empty mark-formatting node even where
                // CT_PPrBase forbids it (style, numbering, defaults).
                !(name == "pPr" && c.tag_name().name() == "rPr" && !c.has_children())
            })
            .collect();
        props.sort_by_key(|c| {
            order
                .iter()
                .position(|&n| n == c.tag_name().name())
                .unwrap_or(order.len())
        });
        for child in props {
            emit(child, source, out);
        }
    }
    out.push_str(&source[last.range().end..node.range().end]);
}
