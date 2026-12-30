//! Exercise the real child process, including both sides of capability gating.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::{fs, path::Path};

const URI: &str = "ui://rdgen/editor";
const MIME: &str = "text/html;profile=mcp-app";
const ST: &str = include_str!("../../../../Migration/mcp/ST-001.md");
const CLI: &str = env!("CARGO_BIN_EXE_GenDoc_CLI");

struct Client(Child, BufReader<ChildStdout>, u32);
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Client {
    fn start(dir: &Path, mime: Option<&str>) -> Self {
        let mut child = Command::new(CLI)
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
// Host and clients must be different processes. The fixture runs the editor's
// production service with a private CWD, without a window or automatic seeding.
#[test]
fn editor_fixture() {
    if std::env::var_os("RDGEN_SERVICE_FIXTURE").is_some() {
        let _host = rdgen_service::Host::start().unwrap();
        println!("SERVICE_READY");
        std::io::stdout().flush().unwrap();
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
    }
}

struct Workspace(Child, tempfile::TempDir);
impl Workspace {
    fn path(&self) -> &Path {
        self.1.path()
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn workspace() -> Workspace {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir(tmp.path().join("docs")).unwrap();
    fs::write(tmp.path().join("docs/ST-001.md"), ST).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .current_dir(tmp.path())
        .env("RDGEN_SERVICE_FIXTURE", "1")
        .args(["--exact", "editor_fixture", "--nocapture"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    loop {
        let mut line = String::new();
        assert_ne!(
            reader.read_line(&mut line).unwrap(),
            0,
            "service failed to start"
        );
        if line.contains("SERVICE_READY") {
            break;
        }
    }
    Workspace(child, tmp)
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
    // A rejected replacement must leave the last valid proposals intact.
    let duplicate = c.call(
        "rdgen_propose",
        json!({"session":session,"changes":[edits[0],edits[0]]}),
    );
    assert_eq!(duplicate["result"]["isError"], true);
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
fn catalog_selection_preserves_the_extension_and_never_accepts_paths() {
    let dir = workspace();
    let mut c = Client::start(dir.path(), Some(MIME));
    let path = dir.path().join("docs/ST-001.MD");
    fs::write(&path, ST.replace("Сверить состав", "Верхний регистр")).unwrap();
    let args = json!({"document":"ST-001","extension":"MD"});
    let opened = c.read("rdgen_open", args.clone());
    assert_eq!(opened["extension"], "MD");
    let session = &opened["session"];
    let result = c.call("rdgen_view", json!({"session":session,"section":"4.1"}));
    assert!(
        result["result"]["structuredContent"]["node"]["body"]
            .as_str()
            .unwrap()
            .starts_with("Верхний регистр")
    );
    let preview = c.call(
        "rdgen_preview",
        json!({"session":session,"mode":"save","changes":[]}),
    );
    assert_eq!(
        preview["result"]["structuredContent"]["files"]["md"]["path"],
        "docs/ST-001.MD"
    );
    fs::remove_file(path).unwrap();
    assert_eq!(c.call("rdgen_open", args)["result"]["isError"], true);
    for ext in ["txt", "md/../x.md", "Md:stream", ""] {
        let reply = c.call("rdgen_open", json!({"document":"ST-001","extension":ext}));
        assert_eq!(reply["result"]["isError"], true);
    }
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

#[test]
fn client_identifies_itself_without_opening_a_workspace() {
    let version = option_env!("RDGEN_PILOT_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
    let run = |arg: &str| {
        let output = Command::new(CLI).arg(arg).output().unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(run("--version").trim(), format!("GenDoc_CLI {version}"));
    let help = run("--help");
    for mode in ["--workspace", "--cli", "--init", "--demo"] {
        assert!(help.contains(&format!("GenDoc_CLI {mode}")));
    }
}

#[test]
fn unavailable_editor_fails_before_reading_stdin_and_never_touches_disk() {
    let dir = tempfile::tempdir().unwrap();
    for path in [dir.path(), &dir.path().join("missing")] {
        for args in [
            vec![],
            vec!["--cli", "run", "--request", "-"],
            vec!["--init"],
        ] {
            let output = Command::new(CLI)
                .args(&args)
                .arg("--workspace")
                .arg(path)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(6));
            if args.is_empty() {
                assert!(output.stdout.is_empty());
                assert!(String::from_utf8_lossy(&output.stderr).contains("APP_NOT_RUNNING"));
            } else {
                let v: Value = serde_json::from_slice(&output.stdout).unwrap();
                assert_eq!(v["errors"][0]["code"], "APP_NOT_RUNNING");
            }
        }
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn only_the_selected_live_workspace_processes_commands() {
    let dir = workspace();
    // Keep an isolated copy on the same filesystem as the built client.
    // On Linux a concurrent fork can inherit a copy's temporary write handle,
    // making the immediately following exec fail with ETXTBSY.
    let other = tempfile::tempdir_in(Path::new(CLI).parent().unwrap()).unwrap();
    let exe = other
        .path()
        .join(format!("Клиент{}", std::env::consts::EXE_SUFFIX));
    #[cfg(unix)]
    fs::hard_link(CLI, &exe).unwrap();
    #[cfg(not(unix))]
    fs::copy(CLI, &exe).unwrap();
    let run = |cwd: &Path, args: &[&str]| {
        let out = Command::new(&exe)
            .current_dir(cwd)
            .env("PATH", "")
            .args(args)
            .output()
            .unwrap();
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    assert_eq!(
        run(other.path(), &["--cli", "schema"])["errors"][0]["code"],
        "APP_NOT_RUNNING"
    );
    let init = run(
        other.path(),
        &["--init", "--workspace", dir.path().to_str().unwrap()],
    );
    assert_eq!(init["database"]["created"], true, "{init}");
    assert!(dir.path().join("template.db").is_file());
    assert!(dir.path().join(".rdgen-state/recovery.db").is_file());
    assert!(dir.path().join("docs/documents.base").is_file());
    assert_eq!(
        run(dir.path(), &["--cli", "schema", "--type", "ST", "--json"])["type"],
        "ST"
    );
    assert_eq!(run(dir.path(), &["--cli", "invalid"])["ok"], false);
    assert_eq!(fs::read_dir(other.path()).unwrap().count(), 1);
    let mut c = Client::start(dir.path(), None);
    drop(dir);
    // Keep host stdin open. Losing the editor must terminate the adapter too.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        if let Some(status) = c.0.try_wait().unwrap() {
            assert_eq!(status.code(), Some(6));
            break;
        }
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn malformed_native_requests_never_emit_an_approval() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(CLI)
        .current_dir(dir.path())
        .arg("--confirm-mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let _ =
        child.stdin.take().unwrap().write_all(
            &serde_json::to_vec(&json!({"token":"0".repeat(32),"approved":true})).unwrap(),
        );
    let answer = child.wait_with_output().unwrap();
    assert!(answer.stdout.is_empty());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn one_executable_can_prepare_a_fresh_local_demo_without_overwriting_edits() {
    let temp = tempfile::tempdir().unwrap();
    let binary = Path::new(CLI);
    let create = || {
        std::process::Command::new(binary)
            .current_dir(temp.path())
            .args(["--demo", "Мой проект"])
            .output()
            .unwrap()
    };
    let first = create();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let demo = temp.path().join("Мой проект");
    let work = demo.join("Workspace");
    let file = work.join("docs/ST-001.md");
    assert_eq!(fs::read_to_string(&file).unwrap(), ST);
    assert!(!work.join("template.db").exists());
    let config =
        |name| serde_json::from_slice::<Value>(&fs::read(demo.join(name)).unwrap()).unwrap();
    let oc = config("opencode.json");
    let ds = config("dsh-client.json");
    let args = &oc["mcp"]["servers"]["demo"]["command"];
    assert_eq!(oc["experimental"]["mcp_apps"], true);
    assert_eq!(
        std::path::Path::new(args[0].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        binary.canonicalize().unwrap()
    );
    assert_eq!(args[1], "--workspace");
    assert_eq!(
        std::path::Path::new(args[2].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        work.canonicalize().unwrap()
    );
    assert_eq!(ds["command"], args[0]);
    assert_eq!(ds["args"], json!([args[1], args[2]]));
    fs::write(&file, b"local edit").unwrap();
    assert!(!create().status.success());
    assert_eq!(fs::read(&file).unwrap(), b"local edit");
    assert_eq!(config("opencode.json"), oc);
}
