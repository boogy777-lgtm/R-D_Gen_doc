#![cfg(feature = "test-driver")]
//! Exercise the real storage and codecs in a dedicated process and temporary
//! workspace. Verify the receipts against a separate CLI release of each form.
use rdgen_engine::{card, diff, documents, status, submit};
use serde_json::{Value, json};
use std::{env, fs, process::Command};

fn exercise(kind: &str) {
    let empty = json!([]);
    let id = format!("{kind}-001");
    let file = format!("docs/{id}.md");
    let mut source = json!({"new":{"type":kind,"doc_id":id}});
    let initial = card(&source, &empty, None, 100, 0).unwrap();
    assert!(
        initial["missing"]
            .as_array()
            .unwrap()
            .contains(&json!("meta.title"))
    );
    assert_eq!(
        initial["schema"],
        Value::Array(rdgen_engine::field_schema(
            &document_core::Document::new(kind, &id).unwrap()
        ))
    );
    source["if_match"] = initial["etag"].clone();
    let changes = json!([
        {"id":"meta.title","value":"Проверка формы"},
        {"id":"meta.approver","value":"Утверждающий"},
        {"id":"meta.protocol","value":"TEST-001"},
        {"id":"meta.status","value":"проект"},
        {"id":"meta.department","value":"НИОКР"},
        {"id":"body.purpose","value":"Проверить выпуск."},
        {"id":"body.scope","value":"Документы."},
        {"id":"s4","value":"Описание приёмки."},
        {"id":"revision.append","value":{"date":"27.12.2026","author":"Автор","reviewer":"Рецензент","description":"Выпуск"}}
    ]);
    let changed = card(&source, &changes, Some("s4".into()), 2, 0).unwrap();
    assert_eq!(changed["node"]["body"], "Описание приёмки.");
    assert_eq!(changed["missing"], empty);
    assert_eq!(changed["etag"], source["if_match"]);
    let delta = diff(&source, &changes).unwrap();
    assert_eq!(delta[0]["after"], "Проверка формы");
    assert_eq!(delta[7]["after"], "Описание приёмки.");
    assert_eq!(delta[8]["after"][0]["revision"], "1");
    let first = format!("create-{id}");
    let preview = submit(&source, &changes, "save", &first, true, 0).unwrap();
    assert_eq!(preview["state"], "dry_run");
    assert_eq!(preview["files"]["md"]["path"], file);
    assert!(!std::path::Path::new(&file).exists());
    assert!(submit(&source, &changes, "release", &first, true, 0).is_err());
    let saved = submit(&source, &changes, "save", &first, false, 0).unwrap();
    assert_eq!(saved["etag"], preview["etag"]);
    assert_eq!(saved, status(&id, None).unwrap());
    assert_eq!(
        saved,
        submit(&source, &changes, "save", &first, false, 0).unwrap()
    );
    assert_eq!(
        submit(&source, &empty, "save", &first, false, 0)
            .unwrap_err()
            .problem
            .code,
        "REQUEST_ID_CONFLICT"
    );
    assert_eq!(
        submit(&source, &changes, "save", &format!("clash-{id}"), false, 0)
            .unwrap_err()
            .problem
            .code,
        "CONFLICT"
    );
    assert_eq!(
        status("unrelated", Some(&first)).unwrap()["state"],
        "unknown"
    );
    let source = json!({"file":file,"if_match":saved["etag"]});
    let release = format!("release-{id}");
    let dry = submit(&source, &empty, "release", &release, true, 0).unwrap();
    assert_eq!(
        rdgen_engine::submit_confirmed(&source, &empty, "release", &release, &json!({}))
            .unwrap_err()
            .problem
            .code,
        "CONFLICT"
    );
    assert!(!std::path::Path::new(dry["manifest"].as_str().unwrap()).exists());
    let done = rdgen_engine::submit_confirmed(&source, &empty, "release", &release, &dry["files"])
        .unwrap();
    assert_eq!(dry["files"], done["files"]);
    assert!(std::path::Path::new(done["manifest"].as_str().unwrap()).is_file());
    assert_eq!(done, status(&id, None).unwrap());
    assert_eq!(done, status(&id, Some(&release)).unwrap());
    assert_eq!(
        done,
        submit(&source, &empty, "release", &release, false, 0).unwrap()
    );
    assert_eq!(
        done,
        submit(&source, &empty, "release", &release, true, 0).unwrap()
    );
    let job = json!({"v":1,"request_id":format!("cli-{id}"),"source":source,"ops":[],
        "output":{"mode":"release","dir":format!("out/cli-{id}"),"formats":["md","docx"]}});
    fs::write("job.json", job.to_string()).unwrap();
    let cli = Command::new(env!("CARGO_BIN_EXE_rdgen-probe"))
        .args(["run", "--request", "job.json"])
        .output()
        .unwrap();
    let cli: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(cli["ok"], true, "{cli}");
    for format in ["md", "docx"] {
        assert_eq!(
            cli["files"][format]["sha256"],
            done["files"][format]["sha256"]
        );
    }
    let entry = documents(&id, 1, 0).unwrap();
    assert_eq!(entry["documents"][0]["type"], kind);
    assert_eq!(entry["documents"][0]["title"], "Проверка формы");
    assert_eq!(entry["documents"][0]["department"], "НИОКР");
}

#[test]
fn interactive_workspace() {
    let old = env::current_dir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    bootstrap::select(tmp.path(), false).unwrap();
    rdgen_engine::restrict_workspace();
    let catalog = documents("", 20, 0).unwrap();
    assert_eq!(catalog["types"].as_array().unwrap().len(), 7);
    assert!(
        catalog["suggestions"]["ST"]
            .as_str()
            .unwrap()
            .starts_with("ST-")
    );
    let empty = json!([]);
    let child = catalog["catalogs"]["departments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["code"] == "BAR-DF")
        .unwrap();
    assert_eq!(child["parent"], "BAR");
    let first = json!({"new":{"type":"ST","doc_id":"ST-001"}});
    let tag = card(&first, &empty, None, 10, 0).unwrap()["etag"].clone();
    let versioned = json!({"new":first["new"],"if_match":tag});
    assert!(submit(&first, &empty, "save", "a", true, 0).is_err());
    let large = json!([{"id":"s4","value":"Текст с разными буквами. ".repeat(1200)}]);
    let mut offset = 0;
    let mut text = String::new();
    loop {
        let reply = submit(&versioned, &large, "save", "a", true, offset).unwrap();
        text.push_str(reply["markdown"].as_str().unwrap());
        let Some(next) = reply["next_offset"].as_u64() else {
            break;
        };
        offset = next as usize;
    }
    assert!(offset > 0 && text.contains(large[0]["value"].as_str().unwrap()));
    assert_eq!(fs::read_dir(".").unwrap().count(), 0);
    for kind in document_core::TYPES {
        exercise(kind);
    }
    let before = fs::read("docs/ST-001.md").unwrap();
    let current = rdgen_engine::inspect("docs/ST-001.md", vec![], None, 1, 0).unwrap();
    let source = json!({"file":"docs/ST-001.md","if_match":current["etag"]});
    let edits = json!([{"id":"s4","value":"новый текст"},{"id":"s4","value":"итог"}]);
    let rows = diff(&source, &edits).unwrap();
    assert_eq!(
        rows,
        json!([{"id":"s4","before":"Описание приёмки.","after":"итог"}])
    );
    let saved = submit(&source, &edits, "save", "update", false, 0).unwrap();
    assert_eq!(
        saved,
        submit(&source, &edits, "save", "update", false, 0).unwrap()
    );
    assert_eq!(
        fs::read(saved["backup"]["path"].as_str().unwrap()).unwrap(),
        before
    );
    assert_eq!(
        submit(&source, &edits, "save", "stale", false, 0)
            .unwrap_err()
            .problem
            .code,
        "CONFLICT"
    );
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        let other = outside.path().join("x.md");
        fs::write(&other, &before).unwrap();
        std::os::unix::fs::symlink(&other, "docs/other.md").unwrap();
        let alias = json!({"file":"docs/other.md","if_match":current["etag"]});
        assert!(submit(&alias, &edits, "save", "link", false, 0).is_err());
        assert_eq!(fs::read(other).unwrap(), before);
    }
    env::set_current_dir(old).unwrap();
}
