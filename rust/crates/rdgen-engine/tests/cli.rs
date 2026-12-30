#![cfg(feature = "test-driver")]
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::tempdir;
const DRAFT: &str = include_str!("../../../../Migration/fixtures/draft.json");

fn call(root: &Path, args: &[&str], job: &Value, exit: i32) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rdgen-probe"))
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
        let operations = |key: &str| {
            &s["fields"]
                .as_array()
                .unwrap()
                .iter()
                .find(|f| f["key"] == key)
                .unwrap()["operations"]
        };
        assert_eq!(
            operations("meta.author"),
            &json!(["revision.append", "revision.register"])
        );
        assert_eq!(operations("meta.doc_id"), &json!(["document.code"]));
        assert_eq!(
            operations("body.change_log"),
            &json!([
                "revision.append",
                "revision.register",
                "revision.edit",
                "revision.remove"
            ])
        );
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
    let before = include_bytes!("../../../../Migration/fixtures/reference/ST-001.md");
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

#[path = "cases/media.rs"]
mod media;
#[path = "cases/obsidian.rs"]
mod obsidian;

#[test]
fn seven_types_release_with_training_links_and_renumbered_tables() {
    for kind in document_core::TYPES {
        let root = tempdir().unwrap();
        let dir = root.path();
        let mut job = release();
        let id = format!("{kind}-001");
        job["source"]["new"] = json!({"type":kind,"doc_id":id});
        job["output"]["dir"] = json!("out/demo");
        job["ops"].as_array_mut().unwrap().extend([
            json!({"op":"set","field":"body.primary_training","value":"Вводное"}),
            json!({"op":"set","field":"body.recurrent_training","value":"Раз в год"}),
            json!({"op":"set","field":"body.parent_document","value":"Code-7"}),
            json!({"op":"add","field":"body.related_documents","ref":"guide","value":"WM-10"}),
            json!({"op":"edit","id":"guide","value":"WM-11"}),
            json!({"op":"add","field":"body.appendices","ref":"scratch","value":{"title":"Пробная форма"}}),
            json!({"op":"add","field":"body.appendices","ref":"form","value":{"title":"Форма","body":"Текст над первой таблицей"}}),
            json!({"op":"add","field":"body.appendices.tables","parent_id":"form","ref":"old","value":{"title":"До обновления"}}),
            json!({"op":"add","field":"body.appendices.tables","parent_id":"form","ref":"measurement","value":{"title":"Замеры"}}),
            json!({"op":"remove","id":"scratch"}),
            json!({"op":"remove","id":"old"}),
            json!({"op":"edit","id":"measurement","value":{"body":"| Число | Ед. |\n|---|---|\n| 123 | мм |"}}),
            json!({"op":"add","field":"body.appendices","value":{"title":"Журнал","tables":[{"title":"Подписи","body":"Контрольный текст"}]}}),
        ]);
        let answer = run(dir, &job, 0);
        let path = answer["files"]["md"]["path"].as_str().unwrap();
        let md = fs::read_to_string(dir.join(path)).unwrap();
        assert!(md.contains("Вводное") && md.contains("Раз в год"));
        assert!(md.contains("[[Code-7]]") && md.contains("[[WM-11]]"));
        assert!(md.contains("### Таблица 1: Замеры"));
        assert!(md.contains("### Таблица 2: Подписи"));
        assert!(!md.contains("Пробная форма") && !md.contains("До обновления"));
        assert!(
            fs::read(dir.join(format!("out/demo/{id}.docx")))
                .unwrap()
                .starts_with(b"PK")
        );
        let outline = call(
            dir,
            &[
                "inspect",
                "--input",
                path,
                "--select",
                "appendices,tables",
                "--limit",
                "1",
            ],
            &Value::Null,
            0,
        );
        assert_eq!(outline["type"], *kind);
        assert_eq!(outline["next_cursor"], 1);
        assert_eq!(outline["appendices"][0]["id"], "a1");
        assert_eq!(outline["tables"][0]["id"], "a1.t1");
        assert!(!outline.to_string().contains("123 | мм"));
        let page = call(
            dir,
            &[
                "inspect", "--input", path, "--select", "tables", "--cursor", "1", "--node",
                "a2.t1",
            ],
            &Value::Null,
            0,
        );
        assert_eq!(page["tables"][0]["number"], 2);
        assert_eq!(page["node"]["body"], "Контрольный текст");
        assert_eq!(page["node"]["parent_id"], "a2");
        assert!(page.get("next_cursor").is_none());
    }
}

#[test]
fn deleting_an_appendix_invalidates_child_aliases_and_rolls_back_bad_batches() {
    let root = tempdir().unwrap();
    let mut job = draft();
    job["ops"] = json!([
        {"op":"add","field":"body.appendices","ref":"sheet","value":{"title":"Форма"}},
        {"op":"add","field":"body.appendices.tables","ref":"table","parent_id":"sheet","value":{"title":"A"}},
        {"op":"remove","id":"sheet"},
        {"op":"add","field":"body.appendices","value":{"title":"Иная форма","tables":[{"title":"B"}]}},
        {"op":"edit","id":"table","value":{"title":"Подмена"}}
    ]);
    let rejected = run(root.path(), &job, 3);
    assert_eq!(rejected["errors"][0]["op_index"], 4);
    assert_eq!(rejected["errors"][0]["code"], "NODE_NOT_FOUND");
    job["ops"][0]["ref"] = json!("a1");
    assert_eq!(run(root.path(), &job, 3)["errors"][0]["field"], "ref");
    assert!(!root.path().join("out").exists());
}

#[test]
fn structural_batch_rebases_local_names_and_reopens_last_revision() {
    let dir = tempdir().unwrap();
    let mut job = draft();
    job["ops"] = json!([
        {"op":"add","field":"body.sections","parent_id":"s4","ref":"a","value":{"title":"Первый"}},
        {"op":"add","field":"body.sections","parent_id":"s4","ref":"b","value":{"title":"Второй"}},
        {"op":"add","field":"body.sections","parent_id":"b","ref":"detail","value":{"title":"Подробности"}},
        {"op":"move","id":"b","direction":"up"},
        {"op":"move","id":"a","direction":"indent"},
        {"op":"move","id":"detail","direction":"outdent"},
        {"op":"remove","id":"b"},
        {"op":"edit","id":"detail","value":{"body":"Независимый фрагмент"}},
        {"op":"add","field":"body.appendices","ref":"one","value":{"title":"Первое"}},
        {"op":"add","field":"body.appendices","ref":"two","value":{"title":"Второе"}},
        {"op":"add","field":"body.appendices.tables","parent_id":"two","ref":"grid","value":{"title":"Отчёт"}},
        {"op":"move","id":"two","direction":"up"},
        {"op":"edit","id":"grid","value":{"body":"Данные"}},
        {"op":"remove","id":"one"},
        {"op":"revision.append","value":{"date":"27.12.2026","author":"Автор","reviewer":"Инженер","description":"Текст"}},
        {"op":"revision.edit","revision":"1","value":{"author":"Автор 2","description":"Новая запись"}}
    ]);
    let result = run(dir.path(), &job, 0);
    let path = result["files"]["md"]["path"].as_str().unwrap();
    let v = call(
        dir.path(),
        &[
            "inspect",
            "--input",
            path,
            "--select",
            "last_revision,meta.author,appendices",
            "--node",
            "s4.1",
        ],
        &Value::Null,
        0,
    );
    assert_eq!(v["last_revision"]["author"], "Автор 2");
    assert_eq!(v["last_revision"]["description"], "Новая запись");
    assert_eq!(v["fields"]["meta.author"], "Автор 2");
    assert_eq!(v["appendices"][0]["title"], "Второе");
    assert_eq!(v["node"]["body"], "Независимый фрагмент");
    let table = call(
        dir.path(),
        &["inspect", "--input", path, "--node", "a1.t1"],
        &Value::Null,
        0,
    );
    assert_eq!(table["node"]["body"], "Данные");

    // A reference to a descendant of a removed subtree must never silently
    // target the node which subsequently took its old number.
    job["request_id"] = json!("rejected");
    job["output"]["dir"] = json!("out/rejected");
    job["ops"]
        .as_array_mut()
        .unwrap()
        .push(json!({"op":"edit","id":"a","value":{"body":"Ошибка"}}));
    assert_eq!(
        run(dir.path(), &job, 3)["errors"][0]["code"],
        "NODE_NOT_FOUND"
    );
    assert!(!dir.path().join("out/rejected").exists());
}

#[test]
fn schema_reports_structural_commands_and_rejects_writes_to_historical_rows() {
    let dir = tempdir().unwrap();
    let schema = call(dir.path(), &["schema", "--protocol"], &Value::Null, 0);
    let ops = schema["protocol"]["request"]["$defs"]["Command"].to_string();
    let patch = &schema["protocol"]["request"]["$defs"]["RevisionEdit"];
    assert_eq!(patch["minProperties"], 1);
    assert_eq!(patch["properties"]["author"]["type"], "string");
    assert!(patch.get("required").is_none());
    for op in ["move", "revision.edit", "revision.remove"] {
        assert!(ops.contains(op), "{ops}");
    }
    let mut job = draft();
    job["ops"] = json!([
        {"op":"revision.append","value":{"date":"01.01.2026","author":"И","reviewer":"К","description":"Выпуск"}},
        {"op":"revision.append","value":{"date":"02.01.2026","author":"И","reviewer":"Б","description":"Редакция"}},
        {"op":"revision.remove","revision":"1"}
    ]);
    let error = run(dir.path(), &job, 3);
    assert_eq!(error["errors"][0]["code"], "FIELD_READ_ONLY");
    assert_eq!(error["errors"][0]["op_index"], 2);
    assert!(!dir.path().join("out").exists());
}

#[test]
fn raw_addresses_keep_their_original_targets_after_moves_and_deletions() {
    let dir = tempdir().unwrap();
    let mut job = draft();
    job["ops"] = json!([
        {"op":"move","id":"s4","direction":"down"},
        {"op":"edit","id":"s4","value":{"title":"Первоначальный раздел 4"}},
        {"op":"add","field":"body.sections","parent_id":"s4","value":{"title":"Проверка адреса"}},
        {"op":"remove","id":"s5"}
    ]);
    let result = run(dir.path(), &job, 0);
    let path = result["files"]["md"]["path"].as_str().unwrap();
    let reply = call(
        dir.path(),
        &["inspect", "--input", path, "--select", "body.sections"],
        &Value::Null,
        0,
    );
    assert_eq!(reply["sections"][0]["title"], "Первоначальный раздел 4");
    assert_eq!(reply["sections"][1]["id"], "s4.1");
    assert_eq!(reply["sections"][1]["title"], "Проверка адреса");
    job["request_id"] = json!("stale");
    job["output"]["dir"] = json!("out/stale");
    job["ops"]
        .as_array_mut()
        .unwrap()
        .push(json!({"op":"edit","id":"s5","value":{"title":"Не тот раздел"}}));
    assert_eq!(
        run(dir.path(), &job, 3)["errors"][0]["code"],
        "NODE_NOT_FOUND"
    );
    assert!(!dir.path().join("out/stale").exists());
}

#[test]
fn factory_profiles_hms_shield_and_settings_round_trip() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let factory = dir.join("factory");
    fs::create_dir_all(factory.join("_shields")).unwrap();
    fs::write(dir.join("appsettings.json"),r#"{"FactoryPaths":{"Root":"missing"},"ConnectionStrings":{"DraftsDb":"Data Source=private.db"}}"#).unwrap();
    fs::write(
        dir.join("appsettings.Development.json"),
        r#"{"FactoryPaths":{"Root":"factory"}}"#,
    )
    .unwrap();
    for kind in document_core::TYPES {
        let path = factory.join(format!("T_{kind}.md"));
        let name = format!("Shield_{kind}");
        fs::write(
            factory.join("_shields").join(format!("{name}.md")),
            "> [!shield] Защита {{DocId}}",
        )
        .unwrap();
        fs::write(path,format!("---\ndoc_type: {kind}\napprover_role: Комиссия\n---\n<% tp.file.include(\"[[{name}]]\") %>\n# {{{{Title}}}}\n> [!abstract] <% tp.frontmatter.domain %>\n## 4 Сводка\n<% tp.file.cursor(1) %>\n- [x] RACI / JSA / KPI\n## Лист регистрации изменений\n_______\nПример")).unwrap();
    }
    let profiles = call(dir, &["templates"], &Value::Null, 0);
    let list = profiles["templates"].as_array().unwrap();
    assert_eq!(list.len(), 7);
    for (kind, hms) in document_core::TYPES.iter().zip([0, 1, 2, 3, 4, 5, -1]) {
        let item = list.iter().find(|item| item["doc_type"] == *kind).unwrap();
        assert_eq!(item["hms_level"], hms);
        assert_eq!(item["approver_role"], "Комиссия");
    }
    let result = run(dir, &release(), 0);
    assert_eq!(result["template"], "T_ST.md");
    let file = result["files"]["md"]["path"].as_str().unwrap();
    let original = fs::read(dir.join(file)).unwrap();
    let view = call(dir, &["templates", "--input", file], &Value::Null, 0);
    let body = view["preview"].as_str().unwrap();
    assert!(body.contains("Защита ST-001") && body.contains("Проверка комплекта документации"));
    assert!(!body.contains("tp.file.") && !body.contains("tp.frontmatter."));
    assert_eq!(fs::read(dir.join(file)).unwrap(), original);
    assert!(!dir.join("private.db").exists());
    fs::copy(factory.join("T_ST.md"), factory.join("T_duplicate.md")).unwrap();
    call(dir, &["templates"], &Value::Null, 5);
}
