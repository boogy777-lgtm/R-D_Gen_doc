//! Exercise the real Rune event handlers and an independently invoked CLI.
//! Each type has its own blank workspace and two distinct GUI processes.
use super::*;
use serde_json::Value;
use std::{env, path::PathBuf, process::Command as Child};

const TEST: &str = "desktop::tests::acceptance::rune_cli_seven_forms";
const CHILD: &str = "RDGEN_ACCEPTANCE_CHILD";
const FIRST_TITLE: &str = "Черновой заголовок";
const FINAL_TITLE: &str = "Проверка комплекта документации";

fn documents(rt: &mut Runtime<State>) {
    key(rt, Key::Command('3'));
    until(rt, |s| !s.read.is_busy());
    assert_eq!(rt.state.tab, 2);
}

fn wait_job(rt: &mut Runtime<State>) {
    until(rt, |s| s.job.is_none());
    assert!(rt.state.message.is_ok(), "{:?}", rt.state.message);
}

fn create(kind: &str, id: &str) {
    assert!(!Path::new("docs").exists());
    let mut rt = with_drafts();
    documents(&mut rt);
    click(&mut rt, "kind-trigger");
    key(&mut rt, Key::Home);
    for _ in document_core::TYPES
        .iter()
        .take_while(|&&item| item != kind)
    {
        key(&mut rt, Key::Down);
    }
    key(&mut rt, Key::Enter);
    click(&mut rt, "new-id");
    key(&mut rt, Key::Text(id.into()));
    click(&mut rt, "new");
    wait_job(&mut rt);
    assert_eq!(rt.state.workspace.document().doc_type(), kind);
    assert_eq!(rt.state.workspace.document().doc_id(), id);

    // Independent inputs for the reference request in Migration/fixtures.
    // No calls to Workspace::apply, create, open, save or export in this test.
    fill(&mut rt, TITLE, FIRST_TITLE);
    fill(
        &mut rt,
        PURPOSE,
        "Проверить комплектность перед передачей документации.",
    );
    navigate(&mut rt, Key::Down, SCOPE);
    fill(&mut rt, SCOPE, "Комплекты проектной документации.");
    navigate(&mut rt, Key::Down, TERMS);
    fill(&mut rt, "term", "ЛРИ");
    fill(&mut rt, "definition", "Лист регистрации изменений");
    click(&mut rt, "append");
    navigate(&mut rt, Key::Down, "s4");
    click(&mut rt, "add-child");
    fill(&mut rt, "s4.1.title", "Сверка");
    fill(
        &mut rt,
        "s4.1.body",
        "Сверить состав комплекта с ведомостью.",
    );
    navigate(&mut rt, Key::End, LOG);
    fill(&mut rt, "date", "27.12.2026");
    fill(&mut rt, "author", "Автор стенда");
    fill(&mut rt, "reviewer", "Проверяющий стенда");
    fill(&mut rt, "description", "Первый выпуск");
    click(&mut rt, "append");
    key(&mut rt, Key::Command('2'));
    fill(&mut rt, "meta.approver", "Утверждающий стенда");
    fill(&mut rt, "meta.protocol", "TEST-001");
    click(&mut rt, "validate");
    wait_job(&mut rt);
    click(&mut rt, "save");
    wait_job(&mut rt);
    assert!(!rt.state.dirty());
    let source = fs::read_to_string(format!("docs/{id}.md")).unwrap();
    assert!(source.contains(FIRST_TITLE) && source.contains("4.1 Сверка"));
}

fn reopen(kind: &str, id: &str) {
    let mut rt = with_drafts();
    documents(&mut rt);
    let [x, y, w, h] = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("missing table row for {id}"))
        .rect;
    let (x, y) = (x + w * 0.5, y + h * 0.5);
    rt.pointer_move(x, y);
    for _ in 0..2 {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    }
    settle(&mut rt);
    wait_job(&mut rt);
    assert_eq!(rt.state.tab, 0);
    assert_eq!(rt.state.workspace.document().doc_type(), kind);
    assert_eq!(rt.state.workspace.document().title(), FIRST_TITLE);
    fill(&mut rt, TITLE, FINAL_TITLE);
    key(&mut rt, Key::Command('s'));
    wait_job(&mut rt);
    assert!(!rt.state.dirty());
    let markdown = fs::read_to_string(format!("docs/{id}.md")).unwrap();
    assert!(markdown.contains(FINAL_TITLE) && !markdown.contains(FIRST_TITLE));
    key(&mut rt, Key::Command('e'));
    wait_job(&mut rt);
    let docx = rt
        .state
        .release
        .as_ref()
        .expect("Ctrl+E produced no release");
    assert_eq!(
        fs::read_to_string(Path::new(docx).with_extension("md")).unwrap(),
        markdown
    );
    fs::write("release-path.txt", docx).unwrap();
}

fn window(work: &Path, kind: &str, phase: &str) {
    let status = Child::new(env::current_exe().unwrap())
        .current_dir(work)
        .env(CHILD, phase)
        .env("RDGEN_ACCEPTANCE_ROOT", work)
        .env("RDGEN_ACCEPTANCE_TYPE", kind)
        .args(["--ignored", "--exact", TEST, "--nocapture"])
        .status()
        .unwrap();
    assert!(status.success(), "Rune {kind} {phase} failed");
}

fn invoke(binary: &Path, work: &Path, args: &[&str]) -> Value {
    let result = Child::new(binary)
        .current_dir(work)
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    let data: Value = serde_json::from_slice(&result.stdout)
        .unwrap_or_else(|e| panic!("CLI {args:?}: {e}: {result:?}"));
    assert!(
        result.status.success() && data["v"] == 1 && data["ok"] == true,
        "{data}"
    );
    data
}

fn cli_release(binary: &Path, work: &Path, kind: &str, id: &str, first_hash: &str) -> Value {
    // Match both editing histories. Patching an existing YAML scalar uses a
    // quoted string, while a fresh document may emit the same title unquoted.
    let first = invoke(binary, work, &["init"]);
    assert_eq!(first["obsidian"]["created"], 113);
    let run = |job: Value| {
        fs::write(work.join("request.json"), serde_json::to_vec(&job).unwrap()).unwrap();
        invoke(binary, work, &["run", "--request", "request.json"])
    };
    let mut job: Value = serde_json::from_str(include_str!(
        "../../../../../../Migration/fixtures/release.json"
    ))
    .unwrap();
    job["source"]["new"] = json!({"type":kind, "doc_id":id});
    job["request_id"] = json!("initial");
    job["output"] = json!({"mode":"draft","dir":"out/draft","formats":["md"]});
    let title = job["ops"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|op| op["field"] == TITLE)
        .unwrap();
    title["value"] = FIRST_TITLE.into();
    let draft = run(job);
    let original = &draft["files"]["md"];
    let file = format!("docs/{id}.md");
    fs::copy(
        work.join(original["path"].as_str().unwrap()),
        work.join(&file),
    )
    .unwrap();
    assert_eq!(
        storage::digest(&fs::read(work.join(&file)).unwrap()),
        first_hash,
        "initial {id}"
    );
    let inspect = || invoke(binary, work, &["inspect", "--input", &file]);
    let opened = inspect();
    assert_eq!(opened["fields"][TITLE], FIRST_TITLE);
    run(json!({
        "v":1, "request_id":"edit",
        "source":{"file":file,"if_match":opened["etag"]},
        "ops":[{"op":"set","field":TITLE,"value":FINAL_TITLE}],
        "output":{"mode":"update","formats":["md"]}
    }));
    let edited = inspect();
    assert_eq!(edited["fields"][TITLE], FINAL_TITLE);
    run(json!({
        "v":1, "request_id":"release",
        "source":{"file":file,"if_match":edited["etag"]},
        "ops":[],
        "output":{"mode":"release","dir":"out/release","formats":["md","docx"]}
    }))
}

fn compare(binary: &Path, destination: &Path, kind: &str) -> Value {
    let gui = tempfile::tempdir().unwrap();
    let cli = tempfile::tempdir().unwrap();
    let id = format!("{kind}-001");
    window(gui.path(), kind, "create");
    let source = format!("docs/{id}.md");
    let first_hash = storage::digest(&fs::read(gui.path().join(&source)).unwrap());
    let template = gui.path().join("template.db");
    let initial = fs::read(&template).unwrap();
    let resume = invoke(binary, gui.path(), &["init"]);
    assert_eq!(resume["database"]["created"], false);
    assert_eq!(resume["obsidian"]["created"], 0);
    window(gui.path(), kind, "reopen");
    assert_eq!(fs::read(template).unwrap(), initial);
    let inspected = invoke(binary, gui.path(), &["inspect", "--input", &source]);
    assert_eq!(inspected["type"], kind);
    assert_eq!(inspected["doc_id"], id);
    let release = gui
        .path()
        .join(fs::read_to_string(gui.path().join("release-path.txt")).unwrap());

    let reference = cli_release(binary, cli.path(), kind, &id, &first_hash);
    assert_eq!(reference["doc_id"], id);
    let target = destination.join(kind);
    fs::create_dir(&target).unwrap();
    for client in ["gui", "cli"] {
        fs::create_dir(target.join(client)).unwrap();
    }
    let mut summary = json!({"type":kind, "doc_id":id, "initial_md_sha256":first_hash});
    for ext in ["md", "docx"] {
        let gui_bytes = fs::read(release.with_extension(ext)).unwrap();
        let file = &reference["files"][ext];
        let cli_bytes = fs::read(cli.path().join(file["path"].as_str().unwrap())).unwrap();
        let name = format!("{id}.{ext}");
        fs::write(target.join("gui").join(&name), &gui_bytes).unwrap();
        fs::write(target.join("cli").join(&name), &cli_bytes).unwrap();
        let expected = storage::digest(&cli_bytes);
        let actual = storage::digest(&gui_bytes);
        assert_eq!(file["sha256"], expected);
        assert_eq!(actual, expected, "Rune and CLI differ: {name}");
        assert!(!gui_bytes.is_empty() && gui_bytes == cli_bytes, "{name}");
        summary[ext] = json!({"gui_sha256":actual, "cli_sha256":expected, "bytes":gui_bytes.len()});
    }
    println!("{summary}");
    summary
}

#[test]
#[ignore = "requires RDGEN_BIN and a fresh RDGEN_ACCEPTANCE output path"]
fn rune_cli_seven_forms() {
    if let Ok(phase) = env::var(CHILD) {
        let root = PathBuf::from(env::var_os("RDGEN_ACCEPTANCE_ROOT").unwrap());
        assert_eq!(
            env::current_dir().unwrap().canonicalize().unwrap(),
            root.canonicalize().unwrap()
        );
        let kind = env::var("RDGEN_ACCEPTANCE_TYPE").unwrap();
        assert!(document_core::TYPES.contains(&kind.as_str()));
        let id = format!("{kind}-001");
        match phase.as_str() {
            "create" => create(&kind, &id),
            "reopen" => reopen(&kind, &id),
            _ => panic!("unknown phase"),
        }
        return;
    }
    let binary = PathBuf::from(env::var_os("RDGEN_BIN").expect("missing RDGEN_BIN"))
        .canonicalize()
        .unwrap();
    let output = PathBuf::from(env::var_os("RDGEN_ACCEPTANCE").expect("missing RDGEN_ACCEPTANCE"));
    fs::create_dir(&output).unwrap();
    assert_eq!(document_core::TYPES.len(), 7);
    let report: Vec<_> = document_core::TYPES
        .iter()
        .map(|kind| compare(&binary, &output, kind))
        .collect();
    fs::write(
        output.join("report.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
}
