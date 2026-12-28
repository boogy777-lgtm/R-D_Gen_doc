use draft_db::{Error, inspect, snapshot};
use rusqlite::Connection;
use std::fs;
use tempfile::tempdir;

const SCHEMA: &str = include_str!("../src/schema.sql");
const DATA: &str = "
INSERT INTO documents(id,doc_id,doc_type,title,aliases,tags,version,created_at,updated_at)
VALUES(1,'ST-001','ST','Проверка','[1]','[2]',NULL,'a','b');
INSERT INTO document_bodies(document_id,purpose,scope) VALUES(1,'Цель','Область');
INSERT INTO document_terms(document_id,position,term,definition) VALUES(1,1,'Я','А'),(1,0,'А','Б');
INSERT INTO document_sections(document_id,position,title,body) VALUES(1,0,'Начало','Текст');
INSERT INTO document_related_docs(document_id,position,reference) VALUES(1,0,'[[ST-002]]');
INSERT INTO document_change_log(document_id,position,date,revision) VALUES(1,0,'27.12.2026','1');
INSERT INTO doc_type_registry(code,label_ru) VALUES('ST','Стандарт');
INSERT INTO org_structure(domain) VALUES('НИОКР');";

#[test]
fn wal_commits_only_and_exact_contents() {
    let dir = tempdir().unwrap();
    let input = dir.path().join("черновики.db");
    let output = dir.path().join("копия.db");
    let db = Connection::open(&input).unwrap();
    db.execute_batch(SCHEMA).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
        .unwrap();
    db.execute_batch(DATA).unwrap();
    db.execute_batch("BEGIN IMMEDIATE; UPDATE documents SET title='uncommitted';")
        .unwrap();
    let report = snapshot(&input, &output).unwrap();
    assert_eq!(report.len(), 8);
    assert_eq!(report["document_terms"].rows, 2);
    assert!(report.values().all(|v| v.rows > 0));
    assert_eq!(report, inspect(&output).unwrap());
    let copy = Connection::open(&output).unwrap();
    let title: String = copy
        .query_row("SELECT title FROM documents", [], |row| row.get(0))
        .unwrap();
    assert_eq!(title, "Проверка");
    db.execute_batch("ROLLBACK;").unwrap();
    assert_eq!(report, inspect(&input).unwrap());
    copy.execute_batch("UPDATE documents SET version=''")
        .unwrap();
    let modified = inspect(&output).unwrap();
    assert_ne!(modified["documents"], report["documents"]);
    assert_eq!(modified["document_terms"], report["document_terms"]);
}

#[test]
fn errors_never_publish_or_migrate() {
    let dir = tempdir().unwrap();
    let input = dir.path().join("old.db");
    let output = dir.path().join("new.db");
    assert!(snapshot(&input, &output).is_err());
    assert!(!input.exists());
    let db = Connection::open(&input).unwrap();
    db.execute_batch(SCHEMA).unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys=OFF; INSERT INTO document_bodies(document_id) VALUES(123);",
    )
    .unwrap();
    assert!(matches!(snapshot(&input, &output), Err(Error::ForeignKey)));
    db.execute_batch("DELETE FROM document_bodies; DROP INDEX idx_document_terms_doc;")
        .unwrap();
    drop(db);
    let bytes = fs::read(&input).unwrap();
    assert!(matches!(
        snapshot(&input, &output),
        Err(Error::Schema("document_terms"))
    ));
    assert_eq!(fs::read(input).unwrap(), bytes);
    assert!(!output.exists());
}

#[test]
fn exclusive_lock_and_existing_paths_are_not_overwritten() {
    let dir = tempdir().unwrap();
    let input = dir.path().join("test.db");
    let output = dir.path().join("new.db");
    let db = Connection::open(&input).unwrap();
    db.execute_batch(SCHEMA).unwrap();
    db.execute_batch("BEGIN EXCLUSIVE").unwrap();
    assert!(matches!(snapshot(&input, &output), Err(Error::Database(_))));
    assert!(!output.exists());
    db.execute_batch("ROLLBACK").unwrap();
    drop(db);
    let bytes = fs::read(&input).unwrap();
    assert!(matches!(snapshot(&input, &input), Err(Error::Occupied)));
    fs::write(&output, b"existing").unwrap();
    assert!(matches!(snapshot(&input, &output), Err(Error::Occupied)));
    assert_eq!(fs::read(&output).unwrap(), b"existing");
    fs::remove_file(&output).unwrap();
    fs::write(dir.path().join("new.db-wal"), b"existing").unwrap();
    assert!(matches!(snapshot(&input, &output), Err(Error::Occupied)));
    assert_eq!(fs::read(input).unwrap(), bytes);
}

#[test]
fn corrupt_or_truncated_copy_cannot_replace_the_last_verified_snapshot() {
    let dir = tempdir().unwrap();
    let original = dir.path().join("original.db");
    let bad = dir.path().join("corrupt.db");
    let output = dir.path().join("new.db");
    let db = Connection::open(&original).unwrap();
    db.execute_batch(SCHEMA).unwrap();
    db.execute_batch(DATA).unwrap();
    drop(db);
    let before = inspect(&original).unwrap();
    let mut bytes = fs::read(&original).unwrap();
    let half = bytes.len() / 2;
    bytes[0] = 0xff;
    for damaged in [&bytes[..], &bytes[0..half], b""] {
        fs::write(&bad, damaged).unwrap();
        assert!(snapshot(&bad, &output).is_err());
        assert_eq!(fs::read(&bad).unwrap(), damaged);
        assert!(!output.exists());
    }
    assert_eq!(inspect(&original).unwrap(), before);
    assert_eq!(snapshot(&original, &output).unwrap(), before);
    assert_eq!(inspect(&output).unwrap(), before);
}
