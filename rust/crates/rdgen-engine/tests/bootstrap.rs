#![cfg(feature = "test-driver")]
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn cli(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rdgen-probe"));
    cmd.current_dir(dir).arg("--json").stdout(Stdio::piped());
    cmd
}

fn reply(output: Output, success: bool) -> Value {
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.success(), success, "{result}");
    assert_eq!(result["ok"], success);
    assert_eq!(result["v"], 1);
    result
}

fn init(dir: &Path) -> Value {
    reply(cli(dir).arg("init").output().unwrap(), true)
}

#[test]
fn first_run_repeat_and_missing_files_preserve_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Мои проекты");
    reply(
        cli(tmp.path())
            .args(["schema", "--workspace", "Мои проекты"])
            .output()
            .unwrap(),
        false,
    );
    assert!(!dir.exists());
    let first = reply(
        cli(tmp.path())
            .args(["--workspace", "Мои проекты", "init"])
            .output()
            .unwrap(),
        true,
    );
    assert_eq!(first["database"]["created"], true);
    assert_eq!(first["database"]["doc_types"], 34);
    assert_eq!(first["database"]["departments"], 45);
    assert_eq!(first["recovery_created"], true);
    assert_eq!(first["obsidian"]["created"], 113);
    assert!(!tmp.path().join("template.db").exists());
    let initial =
        ["template.db", ".rdgen-state/recovery.db"].map(|p| fs::read(dir.join(p)).unwrap());
    assert_ne!(initial[0], initial[1]);
    let docs = dir.join("docs");
    let card = docs.join("_справочники/типы_документов/ST.md");
    let custom = b"---\ndoc_type: ST\nlabel: Custom\n---\n";
    fs::write(&card, custom).unwrap();
    fs::write(docs.join("documents.base"), "views: []").unwrap();
    fs::write(docs.join("custom.md"), "Notes").unwrap();
    let missing = docs.join("_справочники/подразделения.base");
    let expected = fs::read(&missing).unwrap();
    fs::remove_file(&missing).unwrap();
    for count in [1, 0] {
        let next = init(&dir);
        assert_eq!(next["database"]["created"], false);
        assert_eq!(next["recovery_created"], false);
        assert_eq!(next["obsidian"]["created"], count);
        assert_eq!(next["obsidian"]["pending"], 0);
        assert_eq!(fs::read(&missing).unwrap(), expected);
        assert_eq!(fs::read(&card).unwrap(), custom);
        assert_eq!(fs::read(docs.join("documents.base")).unwrap(), b"views: []");
        assert_eq!(fs::read(docs.join("custom.md")).unwrap(), b"Notes");
        assert_eq!(
            ["template.db", ".rdgen-state/recovery.db"].map(|p| fs::read(dir.join(p)).unwrap()),
            initial
        );
    }
}

#[test]
fn simultaneous_processes_create_one_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let children = [0, 1].map(|_| cli(tmp.path()).arg("init").spawn().unwrap());
    let mut reports = children.map(|c| reply(c.wait_with_output().unwrap(), true));
    reports.sort_by_key(|r| r["obsidian"]["created"].as_u64().unwrap());
    for (r, count) in reports.iter().zip([0, 113]) {
        assert_eq!(r["database"]["created"], count > 0);
        assert_eq!(r["obsidian"]["created"], count);
        assert_eq!(r["recovery_created"], count > 0);
    }
    assert_eq!(
        reports[0]["obsidian"]["etag"],
        reports[1]["obsidian"]["etag"]
    );
}

#[test]
fn broken_or_orphaned_database_is_never_replaced() {
    for name in [
        "template.db",
        "template.db-wal",
        ".rdgen-state/recovery.db",
        ".rdgen-state/recovery.db-journal",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join(name);
        fs::create_dir_all(db.parent().unwrap()).unwrap();
        for bytes in [&b"not a database"[..], b""] {
            fs::write(&db, bytes).unwrap();
            let failure = reply(cli(tmp.path()).arg("init").output().unwrap(), false);
            assert_eq!(failure["errors"][0]["code"], "STORAGE_ERROR");
            assert_eq!(fs::read(&db).unwrap(), bytes);
            assert!(!tmp.path().join("docs").exists());
        }
    }
}

#[cfg(unix)]
#[test]
fn links_cannot_redirect_database_or_vault_creation() {
    use std::os::unix::fs::symlink;
    let other = tempfile::tempdir().unwrap();
    for name in ["template.db", ".rdgen-state", "docs", "template.db-wal"] {
        let tmp = tempfile::tempdir().unwrap();
        symlink(other.path(), tmp.path().join(name)).unwrap();
        reply(cli(tmp.path()).arg("init").output().unwrap(), false);
        assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
    }
}

#[test]
fn slow_first_run_does_not_abort_the_second_initializer() {
    // Reproduce a slow disk without changing the timeout or faking the OS lock.
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join(".rdgen-state");
    fs::create_dir(&state).unwrap();
    let lock = fs::File::create(state.join("writer.lock")).unwrap();
    lock.lock().unwrap();
    let mut second = cli(tmp.path()).arg("init").spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5500));
    assert!(second.try_wait().unwrap().is_none());
    assert!(!tmp.path().join("template.db").exists());
    drop(lock);
    let report = reply(second.wait_with_output().unwrap(), true);
    assert_eq!(report["obsidian"]["created"], 113);
    assert_eq!(init(tmp.path())["obsidian"]["created"], 0);
}
