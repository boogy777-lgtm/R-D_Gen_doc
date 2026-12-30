//! Offline verification and editing of isolated copies of the SQLite draft database.
//! Only explicit bootstrap initializes a workspace. Snapshot and draft APIs
//! always open the source read-only and never write Markdown.
mod bootstrap;
pub use bootstrap::{SeedReport, bootstrap};
mod drafts;
pub mod recovery;
pub use drafts::{Draft, load, save_copy};

use rusqlite::{
    Connection, MAIN_DB, OpenFlags, backup::NO_PROGRESS, config::DbConfig, types::ValueRef,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io, path::Path, time::Duration};
use tempfile::NamedTempFile;
use thiserror::Error;

const TABLES: [&str; 8] = [
    "documents",
    "document_bodies",
    "document_terms",
    "document_sections",
    "document_related_docs",
    "document_change_log",
    "doc_type_registry",
    "org_structure",
];

#[derive(Debug, Error)]
pub enum Error {
    #[error("Не удалось открыть, проверить или скопировать базу SQLite")]
    Database(#[from] rusqlite::Error),
    #[error("База занята. Завершите запись в другом окне и повторите попытку")]
    Busy,
    #[error("Проверьте права на запись в базу и рабочую папку")]
    Access,
    #[error("Не удалось подготовить файл снимка")]
    File(#[from] io::Error),
    #[error("Путь снимка занят или зарезервирован для журнала SQLite")]
    Occupied,
    #[error("Структура таблицы {0} отличается от схемы template.db")]
    Schema(&'static str),
    #[error("Неизвестный формат или версия базы. Проверьте template.db в рабочей папке")]
    Version,
    #[error("Нарушена целостность базы")]
    Integrity,
    #[error("Обнаружены нарушенные внешние ключи")]
    ForeignKey,
    #[error("Содержимое снимка отличается от исходной базы")]
    Mismatch,
    #[error("База изменилась или код документа уже занят. Прочитайте черновик заново")]
    Conflict,
    #[error("Формат template.db не поддерживает эти данные ({0}). Сохраните Markdown")]
    Unsupported(&'static str),
    #[error("Повреждён черновик или неоднозначен порядок записей")]
    InvalidDraft,
}

/// Logical comparison, independent of physical page order or the file header.
#[derive(Debug, PartialEq, Eq)]
pub struct Fingerprint {
    pub rows: u64,
    pub sha256: [u8; 32],
}

pub type Report = BTreeMap<&'static str, Fingerprint>;

fn source(path: &Path) -> Result<Connection, Error> {
    // Deliberately omit CREATE and URI. The caller must pass a local copy.
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(Duration::from_millis(300))?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    db.pragma_update(None, "query_only", true)?;
    Ok(db)
}

fn fingerprint(db: &Connection, sql: &str) -> Result<Fingerprint, Error> {
    let mut statement = db.prepare(sql)?;
    let columns = statement.column_count();
    let mut cursor = statement.query([])?;
    let mut hash = Sha256::new();
    let mut rows = 0;
    hash.update((columns as u64).to_le_bytes());
    while let Some(row) = cursor.next()? {
        rows += 1;
        // Frame variable-length values and distinguish NULL, empty text, and empty blobs.
        for col in 0..columns {
            match row.get_ref(col)? {
                ValueRef::Null => hash.update([0]),
                ValueRef::Integer(n) => {
                    hash.update([1]);
                    hash.update(n.to_le_bytes());
                }
                ValueRef::Real(n) => {
                    hash.update([2]);
                    hash.update(n.to_bits().to_le_bytes());
                }
                value @ (ValueRef::Text(bytes) | ValueRef::Blob(bytes)) => {
                    hash.update([if matches!(value, ValueRef::Text(_)) {
                        3
                    } else {
                        4
                    }]);
                    hash.update((bytes.len() as u64).to_le_bytes());
                    hash.update(bytes);
                }
            }
        }
    }
    Ok(Fingerprint {
        rows,
        sha256: hash.finalize().into(),
    })
}

fn check_objects(db: &Connection) -> Result<(), Error> {
    // Unknown triggers and dependent tables could mutate unrelated records.
    let mut schema = db.prepare(
        "SELECT type,name FROM sqlite_schema WHERE type IN ('trigger','table','view')
             AND name NOT GLOB 'sqlite_*'",
    )?;
    let mut objects = schema.query([])?;
    while let Some(row) = objects.next()? {
        let object_type: String = row.get(0)?;
        let name: String = row.get(1)?;
        if object_type != "table" || !TABLES.contains(&name.as_str()) {
            return Err(Error::Schema("sqlite_schema"));
        }
    }
    Ok(())
}

fn check_integrity(db: &Connection) -> Result<(), Error> {
    if db.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))? != "ok" {
        return Err(Error::Integrity);
    }
    if db.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err(Error::ForeignKey);
    }
    Ok(())
}

fn check_schema(db: &Connection) -> Result<(), Error> {
    let reference = Connection::open_in_memory()?;
    reference.execute_batch(include_str!("schema.sql"))?;
    for table in TABLES {
        // Constant identifiers only. Compare declared columns, constraints,
        // foreign key actions and ordered index keys, not DDL whitespace.
        for sql in [
            format!(
                "SELECT name, type, [notnull], dflt_value, pk, hidden FROM pragma_table_xinfo('{table}') ORDER BY name"
            ),
            format!("SELECT * FROM pragma_foreign_key_list('{table}') ORDER BY id, seq"),
            format!(
                "SELECT i.name, i.[unique], i.origin, i.partial, k.seqno, k.name, k.[desc], k.coll
                     FROM pragma_index_list('{table}') i JOIN pragma_index_xinfo(i.name) k
                     WHERE k.key=1 ORDER BY i.name, k.seqno"
            ),
        ] {
            if fingerprint(db, &sql)? != fingerprint(&reference, &sql)? {
                return Err(Error::Schema(table));
            }
        }
    }
    Ok(())
}

fn audit(db: &Connection) -> Result<Report, Error> {
    check_integrity(db)?;
    check_schema(db)?;
    let mut result = Report::new();
    for table in TABLES {
        let order = match table {
            "document_bodies" => "document_id",
            "document_terms"
            | "document_sections"
            | "document_related_docs"
            | "document_change_log" => "document_id, position, id",
            _ => "id",
        };
        result.insert(
            table,
            fingerprint(db, &format!("SELECT * FROM {table} ORDER BY {order}"))?,
        );
    }
    Ok(result)
}

/// Check all eight tables under one read transaction without exposing row contents.
pub fn inspect(path: &Path) -> Result<Report, Error> {
    let mut db = source(path)?;
    let transaction = db.transaction()?;
    audit(&transaction)
}

fn ensure_available(path: &Path) -> Result<(), Error> {
    let name = path.as_os_str().to_string_lossy().to_ascii_lowercase();
    let sidecars = ["-wal", "-shm", "-journal"];
    if sidecars.iter().any(|suffix| name.ends_with(suffix)) {
        return Err(Error::Occupied);
    }
    for suffix in std::iter::once("").chain(sidecars) {
        let mut candidate = path.as_os_str().to_owned();
        candidate.push(suffix);
        match std::fs::symlink_metadata(candidate) {
            Ok(_) => return Err(Error::Occupied),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Use SQLite's online backup API to include committed WAL pages. Pin the
/// read transaction across validation and backup. Publish a new file only.
pub fn snapshot(input: &Path, destination: &Path) -> Result<Report, Error> {
    let (tmp, expected) = stage(input, destination)?;
    publish(tmp, destination)?;
    Ok(expected)
}

fn stage(input: &Path, destination: &Path) -> Result<(NamedTempFile, Report), Error> {
    ensure_available(destination)?;
    let mut db = source(input)?;
    let transaction = db.transaction()?;
    let expected = audit(&transaction)?;
    let dir = destination.parent().unwrap_or_else(|| Path::new("."));
    let tmp = NamedTempFile::new_in(dir)?;
    transaction.backup(MAIN_DB, tmp.path(), NO_PROGRESS)?;
    transaction.commit()?;
    if inspect(tmp.path())? != expected {
        return Err(Error::Mismatch);
    }
    Ok((tmp, expected))
}

fn publish(tmp: NamedTempFile, destination: &Path) -> Result<(), Error> {
    tmp.as_file().sync_all()?;
    ensure_available(destination)?;
    tmp.persist_noclobber(destination).map_err(|e| e.error)?;
    #[cfg(unix)]
    {
        let dir = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}
