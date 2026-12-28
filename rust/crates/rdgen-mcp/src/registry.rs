use crate::URI;
use rmcp::model::{MetaObject, Tool};
use serde_json::{Value, json};

pub fn app_only(name: &str) -> bool {
    name == "rdgen_view"
}
pub fn known(name: &str) -> bool {
    app_only(name) || matches!(name, "rdgen_open" | "rdgen_inspect")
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
        if apps && (name == "rdgen_open" || app_only(name)) {
            let ui = if name == "rdgen_open" {
                json!({"resourceUri":URI,"visibility":["model","app"]})
            } else {
                json!({"visibility":["app"]})
            };
            tool = tool.with_meta(MetaObject(json!({"ui":ui}).as_object().unwrap().clone()));
        }
        list.push(tool)
    };
    let string = json!({"type":"string"});
    let document = json!({"document":string,"section":string});
    add(
        "rdgen_open",
        "Open workspace document by filename stem (ST-001). Optional section number (4.1).",
        document.clone(),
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
    list
}
