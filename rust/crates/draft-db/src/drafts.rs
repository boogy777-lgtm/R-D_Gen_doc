//! SQLite is a projection of flat drafts, not the canonical Markdown store.
use super::{Error, Report, TABLES, audit, inspect, publish, source, stage};
use document_core::{Document, Revision, Section, Snapshot, Term};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, ToSql, config::DbConfig, params};
use std::path::Path;

/// The document and its database version are always read in one transaction.
/// Clone the document, apply commands, then supply this handle to `save_copy`.
pub struct Draft {
    document: Document,
    version: Report,
}

impl Draft {
    /// Opaque version for clients that cannot keep a database open across restarts.
    pub fn fingerprint(&self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        for table in TABLES {
            hash.update(self.version[table].sha256);
        }
        hash.finalize().into()
    }

    pub fn document(&self) -> &Document {
        &self.document
    }
}

pub fn load(input: &Path, doc_id: &str) -> Result<Option<Draft>, Error> {
    let mut db = source(input)?;
    let tx = db.transaction()?;
    let version = audit(&tx)?;
    Ok(read(&tx, doc_id)?.map(|(_, document)| Draft { document, version }))
}

// The order matches the explicit SELECT and the upsert parameters.
// The C# column "domain" holds DepartmentName.
const META: &[&str] = &[
    "doc_id",
    "doc_type",
    "title",
    "department",
    "status",
    "revision",
    "effective_date",
    "author",
    "owner",
    "approver",
    "approver_role",
    "footer_text",
];

fn compatible(document: &Document) -> Result<(), Error> {
    if document.doc_type() != "ST" {
        return Err(Error::Unsupported("doc_type"));
    }
    if document.sections().iter().any(|s| s.parent_id.is_some()) {
        return Err(Error::Unsupported("body.sections"));
    }
    if !document.snapshot().appendices.is_empty() {
        return Err(Error::Unsupported("body.appendices"));
    }
    let defaults = Snapshot::with_defaults();
    for (name, value) in &document.snapshot().metadata {
        if META.contains(&name.as_str()) {
            if !value.is_string() {
                return Err(Error::Unsupported("meta"));
            }
        } else if defaults.metadata.get(name) != Some(value) {
            return Err(Error::Unsupported("YAML"));
        }
    }
    Ok(())
}

fn ordered<T>(
    db: &Connection,
    id: i64,
    sql: &str,
    decode: impl Fn(&Row<'_>, usize) -> rusqlite::Result<T>,
) -> Result<Vec<T>, Error> {
    let mut statement = db.prepare(sql)?;
    let mut rows = statement.query([id])?;
    let mut values = Vec::new();
    while let Some(row) = rows.next()? {
        if row.get::<_, i64>(0)? != values.len() as i64 {
            return Err(Error::InvalidDraft);
        }
        values.push(decode(row, values.len())?);
    }
    Ok(values)
}

fn read(db: &Connection, doc_id: &str) -> Result<Option<(i64, Document)>, Error> {
    let mut data = Snapshot::with_defaults();
    let id = db
        .query_row(
            "SELECT id,doc_id,doc_type,title,domain,status,revision,effective_date,author,
                owner,approver,approver_role,footer_text FROM documents WHERE doc_id=?1",
            [doc_id],
            |row| {
                for (index, key) in META.iter().enumerate() {
                    let value = row.get::<_, Option<String>>(index + 1)?.unwrap_or_default();
                    data.metadata.insert((*key).into(), value.into());
                }
                row.get::<_, i64>(0)
            },
        )
        .optional()?;
    let Some(id) = id else { return Ok(None) };
    db.query_row(
        "SELECT purpose,scope,primary_training,recurrent_training,parent_document
         FROM document_bodies WHERE document_id=?1",
        [id],
        |row| {
            data.purpose = row.get(0)?;
            data.scope = row.get(1)?;
            data.primary_training = row.get(2)?;
            data.recurrent_training = row.get(3)?;
            data.parent_document = row.get(4)?;
            Ok(())
        },
    )
    .optional()?
    .ok_or(Error::InvalidDraft)?;
    data.terms = ordered(
        db,
        id,
        "SELECT position,term,definition FROM document_terms WHERE document_id=?1 ORDER BY position",
        |r, _| {
            Ok(Term {
                term: r.get(1)?,
                definition: r.get(2)?,
            })
        },
    )?;
    data.sections = ordered(
        db,
        id,
        "SELECT position,title,body FROM document_sections WHERE document_id=?1 ORDER BY position",
        |r, i| Ok(Section::numbered((i + 4).to_string(), r.get(1)?, r.get(2)?)),
    )?;
    data.related_documents = ordered(
        db,
        id,
        "SELECT position,reference FROM document_related_docs WHERE document_id=?1 ORDER BY position",
        |r, _| r.get(1),
    )?;
    data.change_log = ordered(
        db,
        id,
        "SELECT position,date,revision,author,reviewer,description FROM document_change_log
         WHERE document_id=?1 ORDER BY position",
        |r, _| {
            Ok(Revision {
                date: r.get(1)?,
                revision: r.get(2)?,
                author: r.get(3)?,
                reviewer: r.get(4)?,
                description: r.get(5)?,
            })
        },
    )?;
    let document = Document::restore(data, None).map_err(|_| Error::InvalidDraft)?;
    compatible(&document)?;
    Ok(Some((id, document)))
}

/// Write a compatible ST draft to a new database file. None means insert only.
/// A loaded version guards updates against edits in any of the eight source tables.
/// The source is always opened read-only. No schema changes or seeding.
pub fn save_copy(
    input: &Path,
    destination: &Path,
    document: &Document,
    expected: Option<&Draft>,
) -> Result<Report, Error> {
    compatible(document)?;
    let (tmp, before) = stage(input, destination)?;
    if expected
        .is_some_and(|old| old.document.doc_id() != document.doc_id() || old.version != before)
    {
        return Err(Error::Conflict);
    }
    let after = {
        let mut db = Connection::open_with_flags(tmp.path(), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
        // Publish a single file even if the source uses WAL.
        db.execute_batch(
            "PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;",
        )?;
        write(&mut db, document, expected.is_some())?
    };
    if inspect(tmp.path())? != after {
        return Err(Error::Mismatch);
    }
    if inspect(input)? != before {
        return Err(Error::Conflict);
    }
    publish(tmp, destination)?;
    Ok(after)
}

fn write(db: &mut Connection, document: &Document, update: bool) -> Result<Report, Error> {
    let tx = db.transaction()?;
    // Unknown triggers and dependent tables could mutate unrelated records.
    {
        let mut schema = tx.prepare(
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
    }
    let old = read(&tx, document.doc_id())?;
    if old.is_some() != update {
        return Err(Error::Conflict);
    }
    let id = write_metadata(&tx, document, old.as_ref())?;
    let data = document.snapshot();
    tx.execute(
        "INSERT INTO document_bodies(document_id,purpose,scope,primary_training,recurrent_training,parent_document)
         VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(document_id) DO UPDATE SET
            purpose=excluded.purpose, scope=excluded.scope, primary_training=excluded.primary_training,
            recurrent_training=excluded.recurrent_training, parent_document=excluded.parent_document",
        params![id,data.purpose,data.scope,data.primary_training,data.recurrent_training,data.parent_document],
    )?;
    children(
        &tx,
        id,
        "document_terms",
        ["term", "definition"],
        data.terms
            .iter()
            .map(|t| [t.term.as_str(), t.definition.as_str()]),
    )?;
    children(
        &tx,
        id,
        "document_sections",
        ["title", "body"],
        data.sections
            .iter()
            .map(|s| [s.title.as_str(), s.body.as_str()]),
    )?;
    children(
        &tx,
        id,
        "document_related_docs",
        ["reference"],
        data.related_documents.iter().map(|s| [s.as_str()]),
    )?;
    children(
        &tx,
        id,
        "document_change_log",
        ["date", "revision", "author", "reviewer", "description"],
        data.change_log.iter().map(|r| {
            [
                r.date.as_str(),
                r.revision.as_str(),
                r.author.as_str(),
                r.reviewer.as_str(),
                r.description.as_str(),
            ]
        }),
    )?;
    if read(&tx, document.doc_id())?.as_ref().map(|(_, d)| d) != Some(document) {
        return Err(Error::Mismatch);
    }
    let report = audit(&tx)?;
    tx.commit()?;
    Ok(report)
}

fn write_metadata(
    db: &Connection,
    document: &Document,
    old: Option<&(i64, Document)>,
) -> Result<i64, Error> {
    let now: String = db.query_row(
        "SELECT strftime('%Y-%m-%dT%H:%M:%f0000Z','now')",
        [],
        |row| row.get(0),
    )?;
    if let Some((id, original)) = old {
        // Leave opaque aliases/tags/version, NULLs, creation time and row ID intact.
        for &key in &META[2..] {
            let value = document.meta(key);
            if value != original.meta(key) {
                let column = if key == "department" { "domain" } else { key };
                let value = (key == "title" || !value.is_empty()).then_some(value);
                db.execute(
                    &format!("UPDATE documents SET {column}=?1 WHERE id=?2"),
                    params![value, id],
                )?;
            }
        }
        db.execute(
            "UPDATE documents SET updated_at=?1 WHERE id=?2",
            params![now, id],
        )?;
        Ok(*id)
    } else {
        db.execute(
            "INSERT INTO documents(doc_id,doc_type,title,domain,status,revision,effective_date,
                    author,owner,approver,approver_role,footer_text,aliases,tags,created_at,updated_at)
             VALUES(?1,?2,?3,NULLIF(?4,''),NULLIF(?5,''),NULLIF(?6,''),NULLIF(?7,''),NULLIF(?8,''),
                    NULLIF(?9,''),NULLIF(?10,''),NULLIF(?11,''),NULLIF(?12,''),'[]','[]',?13,?13)",
            rusqlite::params_from_iter(META.iter().map(|key| document.meta(key)).chain([now.as_str()])),
        )?;
        Ok(db.last_insert_rowid())
    }
}

// Identifiers are fixed by the four call sites. Bind all external values.
// Only remove trailing rows. Reuse IDs for retained positions.
fn children<'a, const N: usize>(
    db: &Connection,
    id: i64,
    table: &'static str,
    columns: [&'static str; N],
    rows: impl ExactSizeIterator<Item = [&'a str; N]>,
) -> Result<(), Error> {
    db.execute(
        &format!("DELETE FROM {table} WHERE document_id=?1 AND position>=?2"),
        params![id, rows.len() as i64],
    )?;
    let assignments = columns
        .iter()
        .enumerate()
        .map(|(i, column)| format!("{column}=?{}", i + 3))
        .collect::<Vec<_>>()
        .join(",");
    let mut update = db.prepare(&format!(
        "UPDATE {table} SET {assignments} WHERE document_id=?1 AND position=?2"
    ))?;
    let mut insert = db.prepare(&format!(
        "INSERT INTO {table}(document_id,position,{}) VALUES(?,?{})",
        columns.join(","),
        ",?".repeat(N)
    ))?;
    for (i, row) in rows.enumerate() {
        let position = i as i64;
        let args = [&id as &dyn ToSql, &position]
            .into_iter()
            .chain(row.iter().map(|s| s as &dyn ToSql));
        if update.execute(rusqlite::params_from_iter(args.clone()))? == 0 {
            insert.execute(rusqlite::params_from_iter(args))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_in_last_collection_rolls_back_all_six_tables() {
        let mut db = Connection::open_in_memory().unwrap();
        // Inject a late constraint failure on the second revision, after
        // metadata, body, terms, sections, links and the first revision.
        let schema = include_str!("schema.sql").replace(
            "revision TEXT NOT NULL DEFAULT ''",
            "revision TEXT NOT NULL DEFAULT '' CHECK(revision != '2')",
        );
        db.execute_batch(&schema).unwrap();
        let initial = audit(&db).unwrap();
        let document = markdown::decode(include_str!("../probe/ST-002.md")).unwrap();
        assert!(
            matches!(write(&mut db, &document, false), Err(Error::Database(e))
            if e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation))
        );
        assert!(db.is_autocommit());
        assert_eq!(audit(&db).unwrap(), initial);
    }
}
