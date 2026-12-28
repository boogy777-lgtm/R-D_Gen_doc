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
