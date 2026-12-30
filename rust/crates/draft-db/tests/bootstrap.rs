use draft_db::{Error, SeedReport, bootstrap, inspect};
use rusqlite::Connection;
use std::{fs, path::Path, sync::Barrier, thread};
use tempfile::tempdir;

const SCHEMA: &str = include_str!("../src/schema.sql");
const USER_DOC: &str = "INSERT INTO documents(doc_id,doc_type,title,created_at,updated_at)
    VALUES('ST-001','ST','Пользовательская запись','a','b');";

fn execute(path: &Path, sql: &str) {
    Connection::open(path).unwrap().execute_batch(sql).unwrap();
}

#[test]
fn first_run_is_complete_and_second_run_is_byte_identical() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("template.db");
    assert_eq!(
        bootstrap(&path).unwrap(),
        SeedReport {
            created: true,
            doc_types: 34,
            departments: 45
        }
    );
    let report = inspect(&path).unwrap();
    assert_eq!(report.len(), 8);
    assert_eq!(report["doc_type_registry"].rows, 34);
    assert_eq!(report["org_structure"].rows, 45);
    assert_eq!(report["documents"].rows, 0);
    {
        let db = Connection::open(&path).unwrap();
        assert!(
            db.prepare(
                "SELECT 1 FROM org_structure WHERE domain='RD-DCS'
                           AND is_root=0 AND comps='RD' AND parent_code IS NULL"
            )
            .unwrap()
            .exists([])
            .unwrap()
        );
        assert!(
            db.prepare(
                "SELECT 1 FROM doc_type_registry WHERE code='Policy'
                           AND id=1 AND label_ru='Политика' AND length(description)>0"
            )
            .unwrap()
            .exists([])
            .unwrap()
        );
    }
    let bytes = fs::read(&path).unwrap();
    assert_eq!(bootstrap(&path).unwrap(), SeedReport::default());
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn catalogs_are_independent_and_user_rows_survive() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("template.db");
    execute(&path, SCHEMA);
    execute(&path, USER_DOC);
    execute(
        &path,
        "INSERT INTO doc_type_registry(code,label_ru) VALUES ('ST','Мой стандарт')",
    );
    let source = inspect(&path).unwrap();
    assert_eq!(
        bootstrap(&path).unwrap(),
        SeedReport {
            departments: 45,
            ..Default::default()
        }
    );
    let second = inspect(&path).unwrap();
    assert_eq!(second["doc_type_registry"], source["doc_type_registry"]);
    execute(
        &path,
        "DELETE FROM doc_type_registry;
        UPDATE org_structure SET position='Отдел' WHERE domain='RD';
        DELETE FROM org_structure WHERE domain<>'RD'",
    );
    let changed = inspect(&path).unwrap();
    assert_eq!(
        bootstrap(&path).unwrap(),
        SeedReport {
            doc_types: 34,
            ..Default::default()
        }
    );
    let after = inspect(&path).unwrap();
    assert_eq!(after["org_structure"], changed["org_structure"]);
    assert_eq!(after["documents"], source["documents"]);
}

#[test]
fn placeholder_rows_do_not_prevent_seeding_or_get_deleted() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("template.db");
    execute(&path, SCHEMA);
    execute(
        &path,
        "INSERT INTO doc_type_registry(code,label_ru,description) VALUES('ST','---','Заметка');
        INSERT INTO org_structure(domain,position) VALUES ('-','Сохранить')",
    );
    let reported = bootstrap(&path).unwrap();
    assert_eq!((reported.doc_types, reported.departments), (33, 45));
    let db = Connection::open(&path).unwrap();
    assert!(
        db.prepare("SELECT 1 FROM doc_type_registry WHERE code='ST' AND description='Заметка'")
            .unwrap()
            .exists([])
            .unwrap()
    );
    assert!(
        db.prepare("SELECT 1 FROM org_structure WHERE domain='-' AND position='Сохранить'")
            .unwrap()
            .exists([])
            .unwrap()
    );
    assert_eq!(bootstrap(&path).unwrap(), SeedReport::default());
}

#[test]
fn footer_migration_preserves_existing_rows() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("template.db");
    execute(&path, &SCHEMA.replace("footer_text TEXT,", ""));
    execute(&path, USER_DOC);
    assert!(!bootstrap(&path).unwrap().created);
    assert_eq!(inspect(&path).unwrap()["documents"].rows, 1);
    let db = Connection::open(&path).unwrap();
    assert!(
        db.prepare(
            "SELECT 1 FROM documents WHERE title='Пользовательская запись' AND footer_text IS NULL"
        )
        .unwrap()
        .exists([])
        .unwrap()
    );
}

#[test]
fn rejects_future_foreign_corrupt_or_unexpected_database_without_replacement() {
    for sql in [
        "PRAGMA user_version=1",
        "PRAGMA application_id=55",
        "PRAGMA foreign_keys=OFF; INSERT INTO document_bodies(document_id) VALUES(5)",
        "DROP TABLE org_structure",
        "DROP INDEX idx_document_terms_doc",
        "CREATE TRIGGER unexpected AFTER INSERT ON org_structure BEGIN DELETE FROM documents; END",
    ] {
        let dir = tempdir().unwrap();
        let path = dir.path().join("template.db");
        execute(&path, SCHEMA);
        execute(&path, USER_DOC);
        execute(&path, sql);
        let before = fs::read(&path).unwrap();
        assert!(bootstrap(&path).is_err(), "{sql}");
        assert_eq!(fs::read(&path).unwrap(), before, "{sql}");
    }
    let dir = tempdir().unwrap();
    let path = dir.path().join("template.db");
    for bytes in [vec![], vec![0xdb; 4096]] {
        fs::write(&path, &bytes).unwrap();
        assert!(bootstrap(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn stale_sidecars_and_directories_block_publication() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("template.db");
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = dir.path().join(format!("template.db{suffix}"));
        fs::write(&sidecar, b"preserve").unwrap();
        assert!(matches!(bootstrap(&path), Err(Error::Occupied)));
        assert!(!path.exists());
        assert_eq!(fs::read(&sidecar).unwrap(), b"preserve");
        fs::remove_file(sidecar).unwrap();
    }
    fs::create_dir(&path).unwrap();
    assert!(matches!(bootstrap(&path), Err(Error::Occupied)));
}

#[test]
fn second_catalog_failure_rolls_back_first_catalog_and_migration() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("template.db");
    let schema = SCHEMA.replace("footer_text TEXT,", "").replace(
        "domain TEXT NOT NULL UNIQUE",
        "domain TEXT NOT NULL UNIQUE CHECK(domain != 'RD-DCS')",
    );
    execute(&path, &schema);
    execute(&path, USER_DOC);
    let before = fs::read(&path).unwrap();
    assert!(bootstrap(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn two_writers_seed_an_existing_database_once() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("template.db");
    execute(&path, SCHEMA);
    let ready = Barrier::new(2);
    let write = || {
        ready.wait();
        bootstrap(&path).unwrap()
    };
    thread::scope(|scope| {
        let first = scope.spawn(write);
        let other = write();
        let one = first.join().unwrap();
        assert_eq!(one.doc_types + other.doc_types, 34);
        assert_eq!(one.departments + other.departments, 45);
    });
    let checked = inspect(&path).unwrap();
    assert_eq!(checked["doc_type_registry"].rows, 34);
    assert_eq!(checked["org_structure"].rows, 45);
}
