//! Narrow adapter for docx-rs 0.4.22 serialization defects. Keep the builder
//! responsible for parts, escaping, content types and relationships. Pack the C# profile and its embedded media.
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
        let mut state = State {
            images: !xml.media.is_empty(),
            drawing_id: 0,
        };
        emit(node, source, &mut out, &mut state);
        Document::parse(&out).map_err(|e| e.to_string())?;
        buffer
            .start_file(name, SimpleFileOptions::default())
            .map_err(|e| e.to_string())?;
        buffer
            .write_all(out.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    for (id, png) in xml.media {
        buffer
            .start_file(format!("word/media/{id}.png"), SimpleFileOptions::default())
            .map_err(|e| e.to_string())?;
        buffer.write_all(&png).map_err(|e| e.to_string())?;
    }
    Ok(buffer.finish().map_err(|e| e.to_string())?.into_inner())
}

struct State {
    images: bool,
    drawing_id: usize,
}

fn emit(node: Node<'_, '_>, source: &str, out: &mut String, state: &mut State) {
    let name = node.tag_name().name();
    let normal = name == "style"
        && node
            .attributes()
            .any(|a| a.name() == "styleId" && a.value() == "Normal");
    // Do not publish dangling references to unused docx-rs defaults.
    let keep = match name {
        // docx-rs prepends docDefaults and an empty Normal even when the
        // caller defines Normal. Keeping both changes font metrics in Writer.
        "docDefaults" => false,
        // The extra built-in list supplied by docx-rs is unused. The exporter
        // defines its own bullet and decimal lists numbered 2 and higher.
        "abstractNum" | "num" => !node
            .attributes()
            .any(|a| matches!(a.name(), "abstractNumId" | "numId") && a.value() == "1"),
        "style" if normal => node
            .children()
            .any(|n| n.has_tag_name("rPr") && n.has_children()),
        "Relationship" => {
            node.attribute("Type")
                .is_some_and(|t| t.ends_with("/image") || t.ends_with("/hyperlink"))
                || matches!(
                    node.attribute("Target"),
                    Some(
                        "word/document.xml"
                            | "styles.xml"
                            | "numbering.xml"
                            | "header1.xml"
                            | "footer1.xml"
                    )
                )
        }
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
        "Default" => {
            matches!(node.attribute("Extension"), Some("rels" | "xml"))
                || (state.images && node.attribute("Extension") == Some("png"))
        }
        _ => true,
    };
    if !keep {
        return;
    }
    // docx-rs 0.4.22 hard-codes wp:docPr/@id to 1 for every picture.
    if name == "docPr"
        && let Some(attr) = node.attributes().find(|a| a.name() == "id")
    {
        state.drawing_id += 1;
        out.push_str(&source[node.range().start..attr.range_value().start]);
        out.push_str(&state.drawing_id.to_string());
        out.push_str(&source[attr.range_value().end..node.range().end]);
        return;
    }
    if let Some(attr) = match name {
        "gridCol" => node.attributes().find(|a| a.name() == "type"),
        "ind" => node
            .attributes()
            .find(|a| a.name() == "right" && a.value() == "0"),
        _ => None,
    } {
        out.push_str(&source[node.range().start..attr.range().start]);
        out.push_str(&source[attr.range().end..node.range().end]);
        return;
    }
    let (Some(first), Some(last)) = (node.first_element_child(), node.last_element_child()) else {
        out.push_str(&source[node.range()]);
        return;
    };
    if normal {
        out.push_str(r#"<w:style w:type="paragraph" w:styleId="Normal" w:default="true">"#);
    } else {
        out.push_str(&source[node.range().start..first.range().start]);
    }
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
            "rStyle", "rFonts", "b", "bCs", "i", "iCs", "strike", "vanish", "color", "sz", "szCs",
            "u", "shd",
        ],
        "tblPr" => &["tblW", "jc", "tblInd", "tblBorders"],
        _ => &[],
    };
    let children = node.children().filter(Node::is_element);
    if name == "Relationships" {
        // docx-rs collects hyperlink relationships in a HashMap.
        // Leave the fixed relationships unchanged and sort only links.
        let mut rels: Vec<_> = children.collect();
        rels.sort_by_key(|r| r.attribute("Id").filter(|id| id.starts_with("rIdLink")));
        for child in rels {
            emit(child, source, out, state);
        }
    } else if order.is_empty() {
        for child in children {
            emit(child, source, out, state);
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
            emit(child, source, out, state);
        }
    }
    // docx-rs 0.4.22 lacks tblHeader. Only a repeatable first body row
    // receives cantSplit from the Markdown table converter.
    if name == "trPr"
        && first.has_tag_name("cantSplit")
        && node.parent().is_some_and(|row| {
            row.prev_sibling_element()
                .is_none_or(|p| !p.has_tag_name("tr"))
        })
    {
        out.push_str("<w:tblHeader/>");
    }
    out.push_str(&source[last.range().end..node.range().end]);
}
