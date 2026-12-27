use draft_db::{Error, recovery};
use rusqlite::Connection;
use std::fs;

#[test]
fn corruption_is_not_an_editor_conflict_and_deleted_stores_are_not_recreated() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recovery.db");
    let copy = dir.path().join("intact.db");
    let entry = recovery::save(&path, None, "ST-1", b"complete state").unwrap();
    fs::copy(&path, &copy).unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute_batch("UPDATE recovery SET checksum=zeroblob(32)")
        .unwrap();
    drop(db);
    assert!(matches!(
        recovery::load(&path, &entry),
        Err(Error::Integrity)
    ));
    assert!(matches!(
        recovery::clear(&path, &entry),
        Err(Error::Integrity)
    ));
    assert!(matches!(
        recovery::save(&path, Some(&entry), "ST-1", b"new"),
        Err(Error::Integrity)
    ));
    fs::remove_file(&path).unwrap();
    assert!(recovery::load(&path, &entry).is_err());
    assert!(recovery::clear(&path, &entry).is_err());
    assert!(recovery::save(&path, Some(&entry), "ST-1", b"new").is_err());
    assert!(!path.exists());
    // An existing zero-byte file is ambiguous. A read may not initialize it.
    fs::write(&path, []).unwrap();
    assert!(recovery::list(&path).is_err());
    assert_eq!(fs::metadata(&path).unwrap().len(), 0);
    assert_eq!(recovery::load(&copy, &entry).unwrap(), b"complete state");
}

#[test]
fn interrupted_sqlite_write_preserves_the_committed_generation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recovery.db");
    let first = recovery::save(&path, None, "ST-1", b"old").unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute_batch("BEGIN IMMEDIATE; DELETE FROM recovery")
        .unwrap();
    assert_eq!(recovery::list(&path).unwrap(), std::slice::from_ref(&first));
    assert_eq!(recovery::load(&path, &first).unwrap(), b"old");
    assert!(recovery::save(&path, Some(&first), "ST-1", b"new").is_err());
    drop(db); // Implicit rollback on connection loss.
    assert_eq!(recovery::load(&path, &first).unwrap(), b"old");
    let next = recovery::save(&path, Some(&first), "ST-1", b"retry").unwrap();
    assert_eq!(recovery::load(&path, &next).unwrap(), b"retry");
    let integrity: String = Connection::open(&path)
        .unwrap()
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
}
