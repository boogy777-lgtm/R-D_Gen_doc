use super::*;

fn preview(dir: &Path) -> Value {
    call(dir, &["index"], &Value::Null, 0)
}
fn sync(dir: &Path, snapshot: &Value, exit: i32) -> Value {
    call(
        dir,
        &["index", "--if-match", snapshot["etag"].as_str().unwrap()],
        &Value::Null,
        exit,
    )
}
fn types(dir: &Path) -> Value {
    call(dir, &["index", "--catalog", "types"], &Value::Null, 0)
}

#[test]
fn preview_is_read_only_and_first_sync_is_idempotent() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let start = preview(dir);
    assert_eq!(start["pending"], 113);
    assert_eq!(start["state"], "preview");
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
    let result = sync(dir, &start, 0);
    assert_eq!(result["created"], 113);
    assert_eq!(result["pending"], 0);
    assert_eq!(result["customized"], json!([]));
    assert_eq!(
        result["counts"],
        json!({"departments":45,"disciplines":16,"roles":8,"statuses":5,"types":34})
    );
    assert_eq!(
        result["skipped_windows_device"],
        "_справочники/дисциплины/CON.md"
    );
    let list = fs::read_to_string(dir.join("docs/_справочники/дисциплины.md")).unwrap();
    assert!(list.lines().any(|line| line == "- CON"));
    let views = fs::read_to_string(dir.join("docs/documents.base")).unwrap();
    assert_eq!(views.matches("type: table").count(), 4);
    assert!(views.contains("!file.folder.contains(\"_шаблоны\")"));
    assert_eq!(sync(dir, &result, 0)["created"], 0);
    assert_eq!(preview(dir)["etag"], result["etag"]);
}

#[test]
fn externally_edited_cards_and_views_survive_repair() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let docs = dir.join("docs");
    let folder = docs.join("_справочники/типы_документов");
    fs::create_dir_all(&folder).unwrap();
    let note = "\u{feff}---\r\ndoc_type: ST\r\nlabel: Мой стандарт # имя\r\ntags: [проект]\r\n---\r\n\r\n# [[Заметка]]\r\n";
    let view = "# Мой вид\r\nviews: []\r\n";
    fs::write(folder.join("renamed.md"), note).unwrap();
    fs::write(docs.join("documents.base"), view).unwrap();
    fs::write(docs.join("СТ-001.md"), "Файл пользователя").unwrap();
    let before = types(dir);
    assert_eq!(
        before["rows"],
        json!([{"code":"ST","label":"Мой стандарт"}])
    );
    let added = "---\ndoc_type: DCS\nlabel: Автоматизация\n---\n";
    fs::write(folder.join("DCS.md"), added).unwrap();
    let failure = sync(dir, &before, 4);
    assert_eq!(failure["errors"][0]["code"], "CONFLICT");
    assert!(!docs.join("_справочники/роли").exists());
    let after = types(dir);
    assert_ne!(before["etag"], after["etag"]);
    let done = sync(dir, &after, 0);
    assert_eq!(done["counts"]["types"], 35);
    assert_eq!(done["created"], 111);
    let customized = done["customized"].as_array().unwrap();
    assert!(customized.contains(&json!("documents.base")));
    assert!(customized.contains(&json!("_справочники/типы_документов/renamed.md")));
    assert!(!folder.join("ST.md").exists());
    assert_eq!(fs::read_to_string(folder.join("renamed.md")).unwrap(), note);
    assert_eq!(
        fs::read_to_string(docs.join("documents.base")).unwrap(),
        view
    );
    assert_eq!(
        fs::read_to_string(docs.join("СТ-001.md")).unwrap(),
        "Файл пользователя"
    );
    // A previous attempt created only a subset. Resume without resaving any note.
    fs::remove_file(folder.join("BP.md")).unwrap();
    assert_eq!(sync(dir, &preview(dir), 0)["created"], 1);
    assert_eq!(fs::read_to_string(folder.join("DCS.md")).unwrap(), added);
}

#[test]
fn malformed_or_duplicate_card_blocks_writes() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let tag = preview(dir);
    let folder = dir.join("docs/_справочники/подразделения");
    fs::create_dir_all(&folder).unwrap();
    let invalid = "---\ndepartment: [\n---\n";
    let file = folder.join("bad.md");
    fs::write(&file, invalid).unwrap();
    assert_eq!(sync(dir, &tag, 3)["errors"][0]["code"], "INVALID_REFERENCE");
    assert_eq!(fs::read_to_string(&file).unwrap(), invalid);
    fs::write(file, "---\ndepartment: QHSE\n---\n").unwrap();
    fs::write(folder.join("other.md"), "---\ndepartment: qhse\n---\n").unwrap();
    assert_eq!(sync(dir, &tag, 3)["errors"][0]["code"], "INVALID_REFERENCE");
    assert!(!dir.join("docs/documents.base").exists());
}

#[test]
fn simultaneous_writers_cannot_apply_the_same_stale_plan() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let snapshot = preview(dir);
    // Hold the real workspace lock beyond the short document-write timeout.
    // Both clients must still revalidate their original plan once it is free.
    let state = dir.join(".rdgen-state");
    fs::create_dir(&state).unwrap();
    let lock = fs::File::create(state.join("writer.lock")).unwrap();
    lock.lock().unwrap();
    let mut processes = Vec::new();
    for _ in 0..2 {
        processes.push(
            Command::new(env!("CARGO_BIN_EXE_rdgen-probe"))
                .current_dir(dir)
                .args(["index", "--if-match", snapshot["etag"].as_str().unwrap()])
                .arg("--json")
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
    }
    std::thread::sleep(std::time::Duration::from_millis(5500));
    let both_waiting = processes
        .iter_mut()
        .all(|p| p.try_wait().unwrap().is_none());
    let untouched = !dir.join("docs").exists();
    drop(lock);
    let mut results: Vec<_> = processes
        .into_iter()
        .map(|p| {
            let out = p.wait_with_output().unwrap();
            let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
            (out.status.code().unwrap(), reply)
        })
        .collect();
    results.sort_by_key(|r| r.0);
    let [(ok, created), (stale, rejected)] = results.as_slice() else {
        panic!("Expected two writers")
    };
    assert_eq!((*ok, *stale), (0, 4), "{rejected}");
    assert!(both_waiting && untouched);
    assert_eq!(created["created"], 113);
    assert_eq!(rejected["errors"][0]["code"], "CONFLICT");
    assert_eq!(preview(dir)["pending"], 0);
}

#[cfg(unix)]
#[test]
fn refuses_a_link_to_another_vault() {
    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();
    let dir = root.path();
    let tag = preview(dir);
    fs::create_dir(dir.join("docs")).unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.join("docs/_справочники")).unwrap();
    assert_eq!(sync(dir, &tag, 2)["errors"][0]["code"], "INVALID_INPUT");
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn rejects_windows_name_collisions_and_large_files_before_creation() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let tag = preview(dir);
    let docs = dir.join("docs");
    fs::create_dir(&docs).unwrap();
    fs::write(docs.join("Documents.base"), b"mine").unwrap();
    assert_eq!(sync(dir, &tag, 3)["errors"][0]["code"], "INVALID_REFERENCE");
    assert_eq!(fs::read(docs.join("Documents.base")).unwrap(), b"mine");
    fs::remove_file(docs.join("Documents.base")).unwrap();
    fs::File::create(docs.join("documents.base"))
        .unwrap()
        .set_len(1024 * 1024 + 1)
        .unwrap();
    assert_eq!(sync(dir, &tag, 2)["errors"][0]["code"], "INVALID_INPUT");
    assert!(!docs.join("_справочники").exists());
}
