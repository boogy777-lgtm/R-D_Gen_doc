use document_core::{Command, Document};
use draft_db::{Error, inspect, load, save_copy};
use rusqlite::Connection;
use std::{fs, path::Path};
use tempfile::tempdir;

const FLAT: &str = include_str!("../probe/ST-002.md");
const SCHEMA: &str = include_str!("../src/schema.sql");

fn setup(path: &Path) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch(SCHEMA).unwrap();
    db.execute_batch(
        "INSERT INTO org_structure(domain) VALUES('Бурение');
         INSERT INTO doc_type_registry(code,label_ru) VALUES('ST','Стандарт');",
    )
    .unwrap();
    db
}

#[test]
fn insert_from_wal_and_update_preserve_unedited_columns_and_rows() {
    let dir = tempdir().unwrap();
    let input = dir.path().join("база.db");
    let copy = dir.path().join("копия.db");
    let output = dir.path().join("готово.db");
    let db = setup(&input);
    db.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
        INSERT INTO documents(id,doc_id,doc_type,title,created_at,updated_at)
            VALUES(1,'OTHER','WM','Чужая карточка','old','unchanged');
        INSERT INTO document_bodies(document_id) VALUES(1);
        INSERT INTO document_sections(document_id,position,title,body) VALUES(1,0,'A','B');",
    )
    .unwrap();
    let document = markdown::decode(FLAT).unwrap();
    assert!(load(&input, document.doc_id()).unwrap().is_none());
    let report = save_copy(&input, &copy, &document, None).unwrap();
    assert_eq!(report["documents"].rows, 2);
    assert_eq!(report["document_change_log"].rows, 2);
    assert_eq!(inspect(&input).unwrap()["documents"].rows, 1);
    drop(db);
    let db = Connection::open(&copy).unwrap();
    db.execute_batch(
        "UPDATE documents SET aliases='[1]',tags='[2]',version='legacy',created_at='2024-01-02T03:04:05Z'
         WHERE doc_id='ST-002';",
    )
    .unwrap();
    drop(db);
    let bytes = fs::read(&copy).unwrap();
    let before = inspect(&copy).unwrap();
    let old = load(&copy, "ST-002").unwrap().unwrap();
    assert_eq!(old.document(), &document);
    let mut edited = old.document().clone();
    for (field, value) in [
        ("meta.title", "Текст ' ); --"),
        ("body.purpose", "Новая цель"),
    ] {
        edited
            .apply(Command::Set {
                field: field.into(),
                value: value.into(),
            })
            .unwrap();
    }
    let after = save_copy(&copy, &output, &edited, Some(&old)).unwrap();
    assert_eq!(before, inspect(&copy).unwrap());
    assert_eq!(fs::read(&copy).unwrap(), bytes);
    assert_eq!(after, inspect(&output).unwrap());
    for name in before
        .keys()
        .filter(|&&name| !matches!(name, "documents" | "document_bodies"))
    {
        assert_eq!(before[name], after[name]);
    }
    assert_eq!(
        load(&output, "ST-002").unwrap().unwrap().document(),
        &edited
    );
    let db = Connection::open(output).unwrap();
    assert!(
        db.prepare(
            "SELECT 1 FROM documents WHERE doc_id='ST-002' AND id=2
        AND aliases='[1]' AND tags='[2]' AND version='legacy' AND created_at='2024-01-02T03:04:05Z'"
        )
        .unwrap()
        .exists([])
        .unwrap()
    );
    assert!(
        db.prepare(
            "SELECT 1 FROM documents WHERE id=1 AND title='Чужая карточка'
        AND updated_at='unchanged'"
        )
        .unwrap()
        .exists([])
        .unwrap()
    );
}

#[test]
fn refuse_nested_sections_appendices_and_unstored_metadata() {
    let dir = tempdir().unwrap();
    let input = dir.path().join("input.db");
    let output = dir.path().join("output.db");
    drop(setup(&input));
    let before = fs::read(&input).unwrap();
    for (text, field) in [
        (
            FLAT.replace("## 5 Проверка", "### 4.1 Подраздел\n\n## 5 Проверка"),
            "body.sections",
        ),
        (
            format!("{FLAT}\n## Приложение 1\n\nПрограмма\n"),
            "body.appendices",
        ),
        (
            FLAT.replace("doc_type: ST", "doc_type: ST\nprotocol: 0001"),
            "YAML",
        ),
        (
            FLAT.replace("doc_type: ST", "doc_type: ST\ntags: [проект]"),
            "YAML",
        ),
    ] {
        let document = markdown::decode(&text).unwrap();
        assert!(matches!(save_copy(&input, &output, &document, None),
                         Err(Error::Unsupported(reason)) if reason == field));
        assert!(!output.exists());
    }
    assert_eq!(fs::read(input).unwrap(), before);
}

#[test]
fn refuse_duplicate_keys_stale_updates_and_occupied_destination() {
    let dir = tempdir().unwrap();
    let empty = dir.path().join("initial.db");
    let input = dir.path().join("input.db");
    let output = dir.path().join("output.db");
    drop(setup(&empty));
    let document = markdown::decode(FLAT).unwrap();
    save_copy(&empty, &input, &document, None).unwrap();
    let old = load(&input, "ST-002").unwrap().unwrap();
    assert!(matches!(
        save_copy(&input, &output, &document, None),
        Err(Error::Conflict)
    ));
    let another = Document::new("ST", "ST-003").unwrap();
    assert!(matches!(
        save_copy(&input, &output, &another, Some(&old)),
        Err(Error::Conflict)
    ));
    let journal = dir.path().join("input.db-journal");
    assert!(matches!(
        save_copy(&input, &journal, &another, None),
        Err(Error::Occupied)
    ));
    assert!(!journal.exists());
    let db = Connection::open(&input).unwrap();
    db.execute_batch("UPDATE org_structure SET domain='Изменено извне'")
        .unwrap();
    assert!(matches!(
        save_copy(&input, &output, &document, Some(&old)),
        Err(Error::Conflict)
    ));
    let old = load(&input, "ST-002").unwrap().unwrap();
    db.execute_batch("UPDATE document_sections SET body='Инженер изменил текст'")
        .unwrap();
    assert!(matches!(
        save_copy(&input, &output, &document, Some(&old)),
        Err(Error::Conflict)
    ));
    assert!(!output.exists());
    fs::write(&output, b"preserve").unwrap();
    assert!(matches!(
        save_copy(&input, &output, &another, None),
        Err(Error::Occupied)
    ));
    assert_eq!(fs::read(&output).unwrap(), b"preserve");
}

#[test]
fn reject_ambiguous_children_and_unexpected_schema_side_effects() {
    let dir = tempdir().unwrap();
    let empty = dir.path().join("initial.db");
    let input = dir.path().join("input.db");
    let output = dir.path().join("output.db");
    drop(setup(&empty));
    let document = markdown::decode(FLAT).unwrap();
    save_copy(&empty, &input, &document, None).unwrap();
    let db = Connection::open(&input).unwrap();
    let expected = load(&input, "ST-002").unwrap().unwrap();
    db.execute_batch(
        "CREATE TRIGGER documents AFTER UPDATE ON documents BEGIN DELETE FROM org_structure; END;",
    )
    .unwrap();
    assert!(matches!(
        save_copy(&input, &output, &document, Some(&expected)),
        Err(Error::Schema(_))
    ));
    assert_eq!(inspect(&input).unwrap()["org_structure"].rows, 1);
    assert!(!output.exists());
    db.execute_batch("DROP TRIGGER documents; UPDATE document_terms SET position=0")
        .unwrap();
    assert!(matches!(load(&input, "ST-002"), Err(Error::InvalidDraft)));
    db.execute_batch("DELETE FROM document_bodies").unwrap();
    assert!(matches!(load(&input, "ST-002"), Err(Error::InvalidDraft)));
}

#[test]
fn every_flat_form_survives_two_copies_without_changing_the_source() {
    let dir = tempdir().unwrap();
    let input = dir.path().join("initial.db");
    drop(setup(&input));
    let before = inspect(&input).unwrap();
    for kind in document_core::TYPES {
        let first = dir.path().join(format!("{kind}-first.db"));
        let second = dir.path().join(format!("{kind}-second.db"));
        let id = format!("{kind}-010");
        let text = FLAT
            .replace("ST-002", &id)
            .replace("doc_type: ST", &format!("doc_type: {kind}"));
        let doc = markdown::decode(&text).unwrap();
        save_copy(&input, &first, &doc, None).unwrap();
        let old = load(&first, &id).unwrap().unwrap();
        assert_eq!(old.document(), &doc);
        save_copy(&first, &second, &doc, Some(&old)).unwrap();
        assert_eq!(load(&second, &id).unwrap().unwrap().document(), &doc);
    }
    assert_eq!(inspect(&input).unwrap(), before);
}
