use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::tempdir;
const DRAFT: &str = include_str!("../../../../Migration/fixtures/draft.json");

fn call(root: &Path, args: &[&str], job: &Value, exit: i32) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rdgen"))
        .current_dir(root)
        .args(args)
        .arg("--json")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if !job.is_null() {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(job.to_string().as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(exit), "{value}");
    assert_eq!(value["v"], 1);
    assert_eq!(value["ok"], exit == 0);
    if let Some(id) = job.get("request_id") {
        assert_eq!(value["request_id"], *id);
    }
    value
}
fn draft() -> Value {
    serde_json::from_str(DRAFT).unwrap()
}
fn run(dir: &Path, job: &Value, exit: i32) -> Value {
    call(dir, &["run", "--request", "-"], job, exit)
}
fn status(dir: &Path, job: &Value, exit: i32) -> Value {
    call(dir, &["status", "--request", "-"], job, exit)
}

#[test]
fn schema_status_and_dry_run_have_no_side_effects() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let types = call(dir, &["schema"], &Value::Null, 0);
    assert_eq!(types["types"].as_array().unwrap().len(), 7);
    for kind in types["types"].as_array().unwrap() {
        let s = call(
            dir,
            &["schema", "--type", kind.as_str().unwrap()],
            &Value::Null,
            0,
        );
        assert!(s["fields"].as_array().unwrap().iter().any(|f| f["key"]=="meta.author" && f["operations"]==json!(["revision.append"])));
    }
    let schema = call(dir, &["schema", "--protocol"], &Value::Null, 0);
    assert!(schema["protocol"]["request"]["properties"]["ops"].is_object());
    assert!(schema["protocol"]["response"]["properties"]["ok"].is_object());
    call(dir, &["bad"], &Value::Null, 2);
    assert_eq!(status(dir, &draft(), 0)["state"], "unknown");
    let dry = call(dir, &["run", "--request", "-", "--dry-run"], &draft(), 0);
    assert_eq!(dry["changes"].as_array().unwrap().len(), 4);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
}

#[test]
fn inspect_is_selective_and_refs_are_local() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut job = draft();
    job["ops"].as_array_mut().unwrap().extend([
        json!({"op":"add","field":"body.sections","ref":"part","parent_id":"s4","value":{"title":"Сверка"}}),
        json!({"op":"edit","id":"part","value":{"body":"Скрытый текст"}})
    ]);
    let result = run(dir, &job, 0);
    assert_eq!(result, run(dir, &job, 0));
    assert_eq!(result, status(dir, &job, 0));
    let path = result["files"]["md"]["path"].as_str().unwrap();
    let v = call(
        dir,
        &[
            "inspect",
            "--input",
            path,
            "--select",
            "body.sections,missing",
            "--limit",
            "2",
        ],
        &Value::Null,
        0,
    );
    assert_eq!(v["etag"], result["etag"]);
    assert_eq!(v["next_cursor"], 2);
    assert_eq!(v["sections"][1]["number"], "4.1");
    assert!(!v.to_string().contains("Скрытый текст"));
    let v = call(
        dir,
        &[
            "inspect",
            "--input",
            path,
            "--node",
            "s4.1",
            "--select",
            "body.terms",
        ],
        &Value::Null,
        0,
    );
    assert_eq!(v["node"]["body"], "Скрытый текст");
    assert_eq!(v["fields"]["body.terms"][0]["term"], "ЛРИ");
    fs::write(dir.join(path), "edited").unwrap();
    assert_eq!(status(dir, &job, 4)["errors"][0]["code"], "INTEGRITY_ERROR");
}

#[test]
fn update_has_a_backup_and_checks_etag_before_mutating() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let result = run(dir, &draft(), 0);
    let path = dir.join("docs/ST-002.md");
    fs::create_dir(dir.join("docs")).unwrap();
    fs::copy(
        dir.join(result["files"]["md"]["path"].as_str().unwrap()),
        &path,
    )
    .unwrap();
    let before = fs::read(&path).unwrap();
    let mut job = json!({"v":1,"request_id":"u1","source":{"file":"docs/ST-002.md","if_match":result["etag"]},
        "ops":[{"op":"set","field":"body.purpose","value":"Вторая цель"}],"output":{"mode":"update","formats":["md"]}});
    let done = run(dir, &job, 0);
    assert_eq!(run(dir, &job, 0), done);
    assert_eq!(
        fs::read(dir.join(done["backup"]["path"].as_str().unwrap())).unwrap(),
        before
    );
    let after = fs::read_to_string(&path).unwrap();
    assert!(after.contains("Вторая цель"));
    job["ops"][0]["value"] = json!("Третья цель");
    assert_eq!(
        run(dir, &job, 4)["errors"][0]["code"],
        "REQUEST_ID_CONFLICT"
    );
    job["request_id"] = json!("u2");
    assert_eq!(run(dir, &job, 4)["errors"][0]["code"], "CONFLICT");
    assert_eq!(fs::read_to_string(&path).unwrap(), after);
}

#[test]
fn bad_last_command_and_unsafe_paths_never_publish() {
    let root = tempdir().unwrap();
    let dir = root.path();
    for field in ["meta.doc_type", "meta.author", "body.change_log", "unknown"] {
        let mut job = draft();
        job["ops"]
            .as_array_mut()
            .unwrap()
            .push(json!({"op":"set","field":field,"value":"x"}));
        let fail = run(dir, &job, 3);
        assert_eq!(fail["errors"][0]["op_index"], 4);
        assert_eq!(fail["errors"][0]["field"], field);
    }
    for path in [
        "out/../docs",
        "out/COM1",
        "/tmp/x",
        "out/a:b",
        "out/dir\\x",
        "out/dir.",
    ] {
        let mut job = draft();
        job["output"]["dir"] = json!(path);
        run(dir, &job, 2);
    }
    let mut bad = draft();
    bad["source"]["file"] = json!("docs/fake.md");
    run(dir, &bad, 2);
    bad = draft();
    bad["v"] = json!(2);
    run(dir, &bad, 2);
    assert!(!dir.join("out").exists());
    assert!(!dir.join("docs").exists());
}

#[test]
#[cfg(unix)]
fn symlinks_are_rejected() {
    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("out")).unwrap();
    run(root.path(), &draft(), 2);
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

fn release() -> Value {
    serde_json::from_str(include_str!("../../../../Migration/fixtures/release.json")).unwrap()
}

#[test]
fn release_is_atomic_repeatable_and_recovers_the_receipt() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let job = release();
    let plan = call(dir, &["run", "--request", "-", "--dry-run"], &job, 0);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
    let answers = std::thread::scope(|s| {
        let handles: Vec<_> = (0..4).map(|_| s.spawn(|| run(dir, &job, 0))).collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    let result = &answers[0];
    assert!(answers.iter().all(|v| v == result));
    assert_eq!(result["files"], plan["files"]);
    assert_eq!(result["revision"], "1");
    assert_eq!(result["template"], "synthetic");
    let md = fs::read_to_string(dir.join("out/ST-001-r1/ST-001.md")).unwrap();
    assert_eq!(md.matches("## 4.1 Сверка").count(), 1);
    assert_eq!(md.matches("Первый выпуск").count(), 1);
    let docx = dir.join("out/ST-001-r1/ST-001.docx");
    assert!(fs::read(&docx).unwrap().starts_with(b"PK"));
    // Reproduce the exact durable state after rename but before the last journal write.
    let path = dir
        .join(".rdgen-state")
        .join(format!("{}.json", storage::digest(b"ST-001-release-1")));
    let mut record: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    record["state"] = json!("pending");
    fs::write(&path, record.to_string()).unwrap();
    assert_eq!(status(dir, &job, 0), *result);
    assert_eq!(run(dir, &job, 0), *result);
    fs::write(docx, b"changed").unwrap();
    assert_eq!(status(dir, &job, 4)["errors"][0]["code"], "INTEGRITY_ERROR");
}

#[test]
fn missing_approval_broken_template_and_invalid_xml_never_publish() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut job = release();
    job["ops"].as_array_mut().unwrap().remove(1);
    let result = run(dir, &job, 3);
    assert_eq!(result["missing"], json!(["meta.approver"]));
    let mut job = release();
    job["ops"][0]["value"] = json!("Нет\u{1}XML");
    let failure = run(dir, &job, 5);
    assert_eq!(failure["errors"][0]["code"], "WORD_EXPORT");
    fs::create_dir_all(dir.join("docs/_шаблоны")).unwrap();
    fs::write(dir.join("docs/_шаблоны/T_Стандарт.md"), "no profile").unwrap();
    run(dir, &release(), 5);
    assert!(!dir.join("out").exists());
}

#[test]
fn release_from_file_is_bound_to_the_source_and_profile() {
    let root = tempdir().unwrap();
    let dir = root.path();
    fs::create_dir_all(dir.join("docs/_шаблоны")).unwrap();
    let path = dir.join("docs/ST-001.md");
    let before = include_bytes!("../../../../Migration/fixtures/csharp/ST-001.md");
    fs::write(&path, before).unwrap();
    let inspect = || {
        call(
            dir,
            &[
                "inspect",
                "--input",
                "docs/ST-001.md",
                "--select",
                "body.sections,missing",
            ],
            &Value::Null,
            0,
        )
    };
    let mut job = release();
    job["source"] = json!({"file":"docs/ST-001.md","if_match":inspect()["etag"]});
    job["ops"] = json!([{"op":"set","field":"body.purpose","value":"Внешняя проверка."}]);
    fs::write(
        dir.join("docs/_шаблоны/T_Стандарт.md"),
        "---\ndoc_type: ST\n---\n\n## 4 Профиль\n",
    )
    .unwrap();
    run(dir, &job, 4);
    job["source"]["if_match"] = inspect()["etag"].clone();
    let response = run(dir, &job, 0);
    assert_eq!(response["template"], "docs/_шаблоны/T_Стандарт.md");
    assert_eq!(fs::read(path).unwrap(), before);
    let copy = fs::read_to_string(dir.join("out/ST-001-r1/ST-001.md")).unwrap();
    assert!(copy.contains("Внешняя проверка."));
    assert!(copy.contains("## 4.1 Сверка"));
}

#[path = "cases/obsidian.rs"]
mod obsidian;
