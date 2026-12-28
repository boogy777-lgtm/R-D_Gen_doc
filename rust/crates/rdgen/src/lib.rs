//! JSON v1 operations shared by the CLI and stdio adapter.
//! Only the explicit CLI entry point handles argv, workspace selection and stdio.
mod card;
mod cli;
pub use card::{card, diff, documents, status, submit, submit_confirmed};
pub use cli::cli;
pub mod index;
pub mod protocol;
pub mod run;

use document_core::{Document, NodeId, catalog};
use document_io::{open, template};
pub use protocol::{Failure, Request, Result};
use serde_json::{Value, json};
pub use storage::restrict_workspace;

pub const MAX_REQUEST: u64 = 1024 * 1024;
pub const MAX_RESPONSE: usize = 256 * 1024;

fn read_node(doc: &Document, id: &str) -> Option<Value> {
    let data = doc.snapshot();
    if id.starts_with('s') {
        return Some(json!(doc.sections().iter().find(|s| s.id == id)?));
    }
    Some(match id.parse::<NodeId>().ok()? {
        NodeId::Appendix(a) => {
            let item = data.appendices.get(a)?;
            json!({"id":id, "title":item.title, "body":item.body, "tables":item.tables.len()})
        }
        NodeId::Table(a, t) => {
            let row = data.appendices.get(a)?.tables.get(t)?;
            json!({"id":id,"parent_id":NodeId::Appendix(a).to_string(),"number":doc.table_number(a,t)?,"title":row.title,"body":row.body})
        }
        NodeId::Link(i) => json!({"id":id,"value":data.related_documents.get(i)?}),
        NodeId::Term(i) => {
            let row = data.terms.get(i)?;
            json!({"id":id,"term":row.term,"definition":row.definition})
        }
    })
}

// A page of addresses never materializes the full collection in JSON.
fn page(
    result: &mut Value,
    key: &str,
    nodes: impl Iterator<Item = Value>,
    limit: usize,
    cursor: usize,
) {
    let mut items: Vec<_> = nodes.skip(cursor).take(limit + 1).collect();
    if items.len() > limit {
        items.pop();
        result["next_cursor"] = json!(cursor + limit);
    }
    result[key] = Value::Array(items);
}

/// Read one page from a versioned Markdown snapshot. The current directory
/// must have been selected once at process entry with bootstrap::select.
pub fn inspect(
    input: &str,
    select: Vec<String>,
    node: Option<String>,
    limit: usize,
    cursor: usize,
) -> Result<Value> {
    if !(1..=200).contains(&limit) || select.len() > 64 {
        return Err(Failure::invalid("Допустимы 1–200 узлов и до 64 полей"));
    }
    let (doc, tag, _) = open(input, &template()?)?;
    describe(&doc, &tag, select, node, limit, cursor)
}

fn describe(
    doc: &Document,
    tag: &str,
    select: Vec<String>,
    node: Option<String>,
    limit: usize,
    cursor: usize,
) -> Result<Value> {
    let mut result = json!({"ok":true,"etag":tag,"doc_id":doc.doc_id(),"type":doc.doc_type(),"revision":doc.revision()});
    for key in select {
        match key.as_str() {
            "body.sections" => {
                let entries = doc.sections().iter().map(|s| json!({"id":s.id,"parent_id":s.parent_id,"number":s.number,"title":s.title}));
                page(&mut result, "sections", entries, limit, cursor);
            }
            "appendices" => {
                let entries = doc.snapshot().appendices.iter().enumerate().map(|(i,a)|
                    json!({"id":NodeId::Appendix(i).to_string(),"title":a.title,"tables":a.tables.len()}));
                page(&mut result, "appendices", entries, limit, cursor);
            }
            "tables" => {
                let entries = doc.snapshot().appendices.iter().enumerate().flat_map(|(a,app)|
                    app.tables.iter().enumerate().map(move |(t,row)| (a,t,row))
                ).enumerate().map(|(number,(a,t,row))|
                    json!({"id":NodeId::Table(a,t).to_string(),"parent_id":NodeId::Appendix(a).to_string(),"number":number+1,"title":row.title}));
                page(&mut result, "tables", entries, limit, cursor);
            }
            "last_revision" => result["last_revision"] = json!(doc.change_log().last()),
            "missing" => result["missing"] = json!(doc.missing()),
            _ if catalog().iter().any(|f| f.key == key) => {
                result["fields"][&key] = doc.field(&key).unwrap_or(Value::Null)
            }
            _ => {
                return Err(Failure::domain(document_core::DomainError::UnknownField(
                    key,
                )));
            }
        }
    }
    if let Some(id) = node {
        result["node"] = read_node(doc, &id)
            .ok_or_else(|| Failure::domain(document_core::DomainError::NotFound))?;
    }
    bounded(result)
}

fn bounded(value: Value) -> Result<Value> {
    if value.to_string().len() > MAX_RESPONSE {
        return Err(Failure::new(
            2,
            "RESPONSE_LIMIT",
            "Слишком большой ответ",
            "Сократите --select или --limit",
        ));
    }
    Ok(value)
}

pub fn field_schema(doc: &Document) -> Vec<Value> {
    catalog()
        .iter()
        .map(|spec| {
            let mut field = json!(spec);
            field["required"] = json!(doc.required(spec));
            field
        })
        .collect()
}
