use crate::URI;
use rmcp::model::{MetaObject, Tool};
use serde_json::{Value, json};

pub fn app_only(name: &str) -> bool {
    matches!(
        name,
        "rdgen_view" | "rdgen_documents" | "rdgen_preview" | "rdgen_submit"
    )
}
pub fn known(name: &str) -> bool {
    app_only(name)
        || matches!(
            name,
            "rdgen_open" | "rdgen_inspect" | "rdgen_propose" | "rdgen_status"
        )
}
pub fn tools(apps: bool) -> Vec<Tool> {
    let mut list = vec![];
    let mut add = |name: &'static str,
                   description: &'static str,
                   properties: Value,
                   required: &[&str]| {
        if app_only(name) && !apps {
            return;
        }
        let schema = json!({"type":"object","properties":properties,"required":required,"additionalProperties":false});
        let mut tool = Tool::new(name, description, schema.as_object().unwrap().clone());
        if apps {
            let ui = if name == "rdgen_open" {
                json!({"resourceUri":URI,"visibility":["model","app"]})
            } else if name == "rdgen_status" {
                json!({"visibility":["model","app"]})
            } else if app_only(name) {
                json!({"visibility":["app"]})
            } else {
                json!({"visibility":["model"]})
            };
            tool = tool.with_meta(MetaObject(json!({"ui":ui}).as_object().unwrap().clone()));
        }
        list.push(tool)
    };
    let string = json!({"type":"string"});
    let integer = json!({"type":"integer","minimum":0});
    let changes = json!({"type":"array","maxItems":128,"items":{"type":"object","properties":{
        "id":{"type":"string","description":"e.g. s4.1 (body), meta.title, body.purpose"},
        "value":{"type":["string","boolean","object"]}},"required":["id","value"],"additionalProperties":false}});
    let mode = json!({"type":"string","enum":["save","release"]});
    let document = json!({"document":string,"section":string,"extension":string});
    add(
        "rdgen_open",
        "Open by stem (ST-001), extension (default md) and optional section (4.1).",
        json!({"document":string,"section":string,"extension":string,"type":{"type":"string","description":"Only to create a new draft"},"template":string}),
        &["document"],
    );
    add(
        "rdgen_inspect",
        "Read one section or list missing fields.",
        document,
        &["document"],
    );
    add(
        "rdgen_view",
        "Read a page of the editor.",
        json!({"session":string,"section":string,"cursor":{"type":"integer"},"limit":{"type":"integer"}}),
        &["session"],
    );
    add(
        "rdgen_propose",
        "Propose changes to the opened session without writing. Refresh proposals in the card.",
        json!({"session":string,"changes":changes}),
        &["session", "changes"],
    );
    add(
        "rdgen_status",
        "Read latest or specific publication receipt by document code.",
        json!({"document":string,"request_id":string}),
        &["document"],
    );
    add(
        "rdgen_documents",
        "Search workspace and list available profiles.",
        json!({"search":string,"cursor":integer,"limit":integer}),
        &[],
    );
    add(
        "rdgen_preview",
        "Dry run, optional Markdown page.",
        json!({"session":string,"mode":mode,"changes":changes,"offset":integer}),
        &["session", "mode", "changes"],
    );
    add(
        "rdgen_submit",
        "Request separate native confirmation for this exact preview.",
        json!({"session":string,"mode":mode,"changes":changes,"request_id":string}),
        &["session", "mode", "changes", "request_id"],
    );
    list
}
