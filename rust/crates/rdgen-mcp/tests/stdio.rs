//! Exercise the real child process, including both sides of capability gating.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::{fs, path::Path};

const URI: &str = "ui://rdgen/editor";
const MIME: &str = "text/html;profile=mcp-app";
const ST: &str = include_str!("../../../../Migration/mcp/ST-001.md");

struct Client(Child, BufReader<ChildStdout>, u32);
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Client {
    fn start(dir: &Path, mime: Option<&str>) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rdgen-mcp"))
            .arg("--workspace")
            .arg(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let reader = BufReader::new(child.stdout.take().unwrap());
        let mut client = Self(child, reader, 0);
        let caps = match mime {
            Some(m) => json!({"extensions":{"io.modelcontextprotocol/ui":{"mimeTypes":[m]}}}),
            None => json!({}),
        };
        let init=client.rpc("initialize",json!({"protocolVersion":"2025-11-25","capabilities":caps,"clientInfo":{"name":"test","version":"1"}}));
        assert_eq!(init["result"]["protocolVersion"], "2025-11-25", "{init}");
        assert!(init["result"]["capabilities"]["tools"].is_object());
        writeln!(
            client.0.stdin.as_mut().unwrap(),
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .unwrap();
        client
    }
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.2 += 1;
        writeln!(
            self.0.stdin.as_mut().unwrap(),
            "{}",
            json!({"jsonrpc":"2.0","id":self.2,"method":method,"params":params})
        )
        .unwrap();
        let mut line = String::new();
        assert!(self.1.read_line(&mut line).unwrap() > 0, "EOF at {method}");
        let result: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(result["id"], self.2, "{result}");
        result
    }
    fn call(&mut self, name: &str, args: Value) -> Value {
        self.rpc("tools/call", json!({"name":name,"arguments":args}))
    }
    fn read(&mut self, name: &str, args: Value) -> Value {
        let response = self.call(name, args);
        assert!(
            response["result"]["isError"] != true && response["error"].is_null(),
            "{response}"
        );
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}
fn workspace() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir(tmp.path().join("docs")).unwrap();
    fs::write(tmp.path().join("docs/ST-001.md"), ST).unwrap();
    tmp
}

#[test]
fn legacy_never_gets_ui_or_html() {
    let dir = workspace();
    for mime in [None, Some("text/html")] {
        let mut c = Client::start(dir.path(), mime);
        let registry = c.rpc("tools/list", json!({})).to_string();
        assert!(!registry.contains("rdgen_view") && !registry.contains("ui://"));
        assert_eq!(
            c.rpc("resources/list", json!({}))["result"]["resources"],
            json!([])
        );
        assert!(c.rpc("resources/read", json!({"uri":URI}))["error"].is_object());
        assert!(c.call("rdgen_view", json!({}))["error"].is_object());
        let reply = c.read(
            "rdgen_inspect",
            json!({"document":"ST-001","section":"4.1"}),
        );
        assert_eq!(reply["node"]["title"], "Сверка");
        assert!(c.call("rdgen_open", json!({"document":"../ST-001"}))["result"]["isError"] == true);
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn versioned_session_and_page_in_a_real_stdio_process() {
    let dir = workspace();
    let mut c = Client::start(dir.path(), Some(MIME));
    let registry = c.rpc("tools/list", json!({}));
    let tools = registry["result"]["tools"].as_array().unwrap();
    let meta = |name: &str| &tools.iter().find(|t| t["name"] == name).unwrap()["_meta"]["ui"];
    assert_eq!(meta("rdgen_open")["resourceUri"], URI);
    assert_eq!(meta("rdgen_view")["visibility"], json!(["app"]));
    assert_eq!(
        c.rpc("resources/list", json!({}))["result"]["resources"][0]["mimeType"],
        MIME
    );
    let body = c.rpc("resources/read", json!({"uri":URI}));
    let item = &body["result"]["contents"][0];
    assert_eq!(item["mimeType"], MIME);
    assert_eq!(item["_meta"]["ui"]["csp"]["connectDomains"], json!([]));
    assert!(item["text"].as_str().unwrap().contains("rdgen_view"));
    let open = c.read("rdgen_open", json!({"document":"ST-001","section":"4.1"}));
    assert!(!open.to_string().contains("Сверить состав"));
    let params = json!({"session":open["session"],"section":"4.1","limit":1});
    let view = c.call("rdgen_view", params.clone());
    let page = &view["result"]["structuredContent"];
    assert_eq!(page["node"]["id"], "s4.1", "{view}");
    assert_eq!(page["next_cursor"], 1);
    let mut other = Client::start(dir.path(), Some(MIME));
    assert_eq!(
        other.call("rdgen_view", params.clone())["result"]["isError"],
        true
    );
    fs::write(
        dir.path().join("docs/ST-001.md"),
        ST.replace("Сверка", "Внешняя правка"),
    )
    .unwrap();
    let stale = c.call("rdgen_view", params);
    assert!(stale.to_string().contains("CONFLICT"));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn proposals_and_dry_run_never_write_or_grant_consent() {
    let dir = workspace();
    let mut c = Client::start(dir.path(), Some(MIME));
    let open = c.read("rdgen_open", json!({"document":"ST-001"}));
    let session = &open["session"];
    let edits = json!([{"id":"s4.1","value":"Изменённый пункт"},{"id":"meta.title","value":"Частичная приёмка"}]);
    let offer = c.read("rdgen_propose", json!({"session":session,"changes":edits}));
    assert_eq!(offer["proposed"], 2);
    let params = json!({"session":session,"section":"4.1"});
    let page = c.call("rdgen_view", params);
    assert_eq!(page["result"]["structuredContent"]["proposals"], edits);
    let mut save = json!({"session":session,"mode":"save","changes":[edits[0]]});
    let preview = c.call("rdgen_preview", save.clone());
    let result = &preview["result"]["structuredContent"];
    assert_eq!(result["state"], "dry_run", "{preview}");
    let rendered = result["markdown"].as_str().unwrap();
    assert!(rendered.contains("Изменённый пункт") && !rendered.contains("Частичная приёмка"));
    save["request_id"] = result["request_id"].clone();
    let mut forged = save.clone();
    forged["approved"] = json!(true);
    assert_eq!(c.call("rdgen_submit", forged)["result"]["isError"], true);
    let mut altered = save.clone();
    altered["changes"] = edits;
    assert_eq!(c.call("rdgen_submit", altered)["result"]["isError"], true);
    assert!(
        c.call("rdgen_submit", save.clone())
            .to_string()
            .contains("WORKSPACE_ERROR")
    );
    let db = dir.path().join("template.db");
    fs::write(&db, "broken").unwrap();
    assert!(
        c.call("rdgen_submit", save)
            .to_string()
            .contains("WORKSPACE_ERROR")
    );
    assert_eq!(fs::read_to_string(db).unwrap(), "broken");
    assert!(!dir.path().join(".rdgen-state").exists());
    assert_eq!(
        fs::read_to_string(dir.path().join("docs/ST-001.md")).unwrap(),
        ST
    );
    assert!(!dir.path().join("out").exists());
}

#[test]
fn read_only_creation_and_search_across_all_profiles() {
    let dir = workspace();
    let mut c = Client::start(dir.path(), Some(MIME));
    let list = c.call("rdgen_documents", json!({"search":"ST-001"}));
    let result = &list["result"]["structuredContent"];
    assert_eq!(result["documents"][0]["doc_id"], "ST-001", "{list}");
    for kind in ["BP", "Policy", "ST", "PM", "WM", "Code", "Basis"] {
        let doc = format!("{kind}-002");
        let draft = c.read("rdgen_open", json!({"document":doc,"type":kind}));
        assert_eq!(draft["is_new"], true);
        let page = c.call("rdgen_view", json!({"session":draft["session"]}));
        let body = &page["result"]["structuredContent"];
        assert_eq!(body["type"], kind);
        assert!(
            body["missing"]
                .as_array()
                .unwrap()
                .contains(&json!("meta.title"))
        );
        assert!(!dir.path().join(format!("docs/{doc}.md")).exists());
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}
