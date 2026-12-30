//! Private crash recovery store. The flat draft schema cannot store unfinished edits,
//! nested sections, appendices or original YAML. Never attach the source DB.
use crate::Error;
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, TransactionBehavior, config::DbConfig, params,
};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::Duration;

const APP_ID: i32 = i32::from_be_bytes(*b"RDGN");
const MAX_SIZE: usize = 64 * 1024 * 1024;
const SCHEMA: &str = "CREATE TABLE recovery (
    seq INTEGER PRIMARY KEY AUTOINCREMENT, code TEXT NOT NULL, payload BLOB NOT NULL,
    checksum BLOB NOT NULL, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
) STRICT";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub seq: i64,
    pub code: String,
    pub created_at: String,
    checksum: [u8; 32],
}

fn open(path: &Path, create: bool) -> Result<Connection, Error> {
    // Listing, loading and replacing an existing generation must never
    // recreate a deleted store or initialize an unrelated empty file.
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    if create {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let mut db = Connection::open_with_flags(path, flags)?;
    // The background writer can overlap a FULL sync in another window.
    // Use the workspace writer's lock budget, independent of the edit timer.
    db.busy_timeout(Duration::from_secs(5))?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    db.pragma_update(None, "synchronous", "FULL")?;
    let tx = db.transaction_with_behavior(if create {
        TransactionBehavior::Immediate
    } else {
        TransactionBehavior::Deferred
    })?;
    let id: i32 = tx.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let version: i32 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let objects: i64 = tx.query_row(
        "SELECT COUNT(*) FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*'",
        [],
        |r| r.get(0),
    )?;
    if create && (id, version, objects) == (0, 0, 0) {
        tx.pragma_update(None, "application_id", APP_ID)?;
        tx.pragma_update(None, "user_version", 1)?;
        tx.execute_batch(SCHEMA)?;
    } else if (id, version, objects) != (APP_ID, 1, 1)
        || !tx
            .prepare(
                "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='recovery' AND sql=?",
            )?
            .exists([SCHEMA])?
    {
        return Err(Error::Schema("recovery"));
    }
    tx.commit()?;
    Ok(db)
}

/// Verify a stored recovery database without creating or migrating it.
pub fn verify_read_only(path: &Path) -> Result<(), Error> {
    let db = super::source(path)?;
    let id: i32 = db.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let version: i32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let objects: i64 = db.query_row(
        "SELECT COUNT(*) FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*'",
        [],
        |r| r.get(0),
    )?;
    if (id, version, objects) != (APP_ID, 1, 1)
        || !db
            .prepare(
                "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='recovery' AND sql=?",
            )?
            .exists([SCHEMA])?
    {
        return Err(Error::Schema("recovery"));
    }
    super::check_integrity(&db)
}

/// Publish a fully initialized private DB without replacing a pre-existing
/// file, including a zero-length or damaged one. The caller holds Writer.
pub fn initialize(path: &Path) -> Result<bool, Error> {
    if path.try_exists()? {
        let db = open(path, false)?;
        if db.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))? != "ok" {
            return Err(Error::Integrity);
        }
        return Ok(false);
    }
    super::ensure_available(path)?;
    let dir = path.parent().ok_or(Error::Occupied)?;
    let temp = tempfile::NamedTempFile::new_in(dir)?;
    drop(open(temp.path(), true)?);
    super::publish(temp, path)?;
    Ok(true)
}

pub fn list(path: &Path) -> Result<Vec<Entry>, Error> {
    if !path.try_exists()? {
        return Ok(Vec::new());
    }
    let db = open(path, false)?;
    if db.query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0))? != "ok" {
        return Err(Error::Integrity);
    }
    let mut query =
        db.prepare("SELECT seq, code, created_at, checksum FROM recovery ORDER BY seq DESC")?;
    Ok(query
        .query_map([], |r| {
            Ok(Entry {
                seq: r.get(0)?,
                code: r.get(1)?,
                created_at: r.get(2)?,
                checksum: r.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

fn read(db: &Connection, entry: &Entry) -> Result<Vec<u8>, Error> {
    // A generation is immutable. A changed checksum for an existing seq
    // is corruption, not a second editor retiring the old row.
    let payload: Option<Vec<u8>> = db
        .query_row(
            "SELECT CASE WHEN code=?2 AND checksum=?3 AND length(payload)<=?4 AND created_at=?5
         THEN payload END FROM recovery WHERE seq=?1",
            params![
                entry.seq,
                entry.code,
                entry.checksum,
                MAX_SIZE as i64,
                entry.created_at
            ],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(Error::Conflict)?;
    let payload = payload.ok_or(Error::Integrity)?;
    if Sha256::digest(&payload)[..] != entry.checksum {
        return Err(Error::Integrity);
    }
    Ok(payload)
}

pub fn load(path: &Path, entry: &Entry) -> Result<Vec<u8>, Error> {
    read(&open(path, false)?, entry)
}

fn replace(
    db: &Connection,
    prior: Option<&Entry>,
    value: Option<(&str, &[u8])>,
) -> Result<Option<Entry>, Error> {
    if let Some(entry) = prior {
        // Check the previous value under the same writer lock. No lost update
        // after another window resumes this draft or disk corruption is detected.
        read(db, entry)?;
        db.execute("DELETE FROM recovery WHERE seq=?", [entry.seq])?;
    }
    let Some((code, bytes)) = value else {
        return Ok(None);
    };
    if code.is_empty() || bytes.len() > MAX_SIZE {
        return Err(Error::InvalidDraft);
    }
    let checksum: [u8; 32] = Sha256::digest(bytes).into();
    let next = db.query_row(
        "INSERT INTO recovery(code,payload,checksum) VALUES (?1,?2,?3) RETURNING seq,created_at",
        params![code, bytes, checksum],
        |r| {
            Ok(Entry {
                seq: r.get(0)?,
                code: code.into(),
                created_at: r.get(1)?,
                checksum,
            })
        },
    )?;
    Ok(Some(next))
}

fn commit(
    path: &Path,
    prior: Option<&Entry>,
    value: Option<(&str, &[u8])>,
) -> Result<Option<Entry>, Error> {
    let mut db = open(path, prior.is_none() && value.is_some())?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let result = replace(&tx, prior, value)?;
    tx.commit()?;
    Ok(result)
}

/// None inserts an independent draft, even if a different session uses the same document ID.
pub fn save(path: &Path, prior: Option<&Entry>, code: &str, bytes: &[u8]) -> Result<Entry, Error> {
    commit(path, prior, Some((code, bytes)))
        .map_err(super::bootstrap::write_error)?
        .ok_or(Error::InvalidDraft)
}

pub fn clear(path: &Path, prior: &Entry) -> Result<(), Error> {
    commit(path, Some(prior), None)
        .map_err(super::bootstrap::write_error)
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command, thread, time::Instant};

    #[test]
    fn slow_writer_releases_lock_before_stale_generation_is_checked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recovery.db");
        let first = save(&path, None, "ST-1", b"first").unwrap();
        let mut db = open(&path, false).unwrap();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        let next = replace(&tx, Some(&first), Some(("ST-1", b"second")))
            .unwrap()
            .unwrap();
        thread::scope(|scope| {
            let waiting = scope.spawn(|| save(&path, Some(&first), "ST-1", b"other"));
            // Hold the write lock beyond the editor's 500 ms autosave interval.
            thread::sleep(Duration::from_millis(850));
            tx.commit().unwrap();
            let result = waiting.join().unwrap();
            assert!(matches!(result, Err(Error::Conflict)), "{result:?}");
        });
        assert_eq!(list(&path).unwrap(), std::slice::from_ref(&next));
        assert_eq!(load(&path, &next).unwrap(), b"second");
    }

    #[test]
    fn refuses_flat_schema_stale_snapshot_and_bad_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("template.db");
        Connection::open(&other)
            .unwrap()
            .execute_batch(include_str!("schema.sql"))
            .unwrap();
        let original = fs::read(&other).unwrap();
        assert!(matches!(
            save(&other, None, "ST-1", b"data"),
            Err(Error::Schema(_))
        ));
        assert_eq!(fs::read(&other).unwrap(), original);
        let path = dir.path().join("recovery.db");
        assert!(list(&path).unwrap().is_empty() && !path.exists());
        let v1 = save(&path, None, "ST-1", b"one").unwrap();
        let v2 = save(&path, Some(&v1), "ST-1", b"two").unwrap();
        assert!(matches!(
            save(&path, Some(&v1), "ST-1", b"stale"),
            Err(Error::Conflict)
        ));
        assert!(matches!(clear(&path, &v1), Err(Error::Conflict)));
        assert_eq!(load(&path, &v2).unwrap(), b"two");
        let concurrent = save(&path, None, "ST-1", b"other").unwrap();
        assert_eq!(list(&path).unwrap(), [concurrent.clone(), v2.clone()]);
        clear(&path, &concurrent).unwrap();
        open(&path, false)
            .unwrap()
            .execute("UPDATE recovery SET payload=x'99'", [])
            .unwrap();
        assert!(matches!(load(&path, &v2), Err(Error::Integrity)));
        assert!(matches!(
            save(&path, Some(&v2), "ST-1", b"bad"),
            Err(Error::Integrity)
        ));
    }

    #[test]
    fn killed_writer_recovers_before_and_after_commit() {
        const MARKER: &str = "RDGEN_RECOVERY_CHILD";
        if let Ok(phase) = std::env::var(MARKER) {
            let path = Path::new("recovery.db");
            let prior = list(path).unwrap().pop().unwrap();
            let mut db = open(path, false).unwrap();
            let tx = db
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .unwrap();
            replace(&tx, Some(&prior), Some(("ST-1", &vec![3; 4 * 1024 * 1024]))).unwrap();
            if phase == "after" {
                tx.commit().unwrap();
            }
            fs::write("ready", b"").unwrap();
            loop {
                thread::park();
            }
        }
        for phase in ["before", "after"] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("recovery.db");
            save(&path, None, "ST-1", b"previous").unwrap();
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "recovery::tests::killed_writer_recovers_before_and_after_commit",
                ])
                .current_dir(dir.path())
                .env(MARKER, phase)
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(30);
            while !dir.path().join("ready").exists() {
                if Instant::now() > deadline || child.try_wait().unwrap().is_some() {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("child did not reach {phase}-commit checkpoint");
                }
                thread::sleep(Duration::from_millis(10));
            }
            child.kill().unwrap();
            child.wait().unwrap();
            let entries = list(&path).unwrap();
            assert_eq!(entries.len(), 1);
            let bytes = load(&path, &entries[0]).unwrap();
            if phase == "before" {
                assert_eq!(bytes, b"previous");
            } else {
                assert_eq!(bytes, vec![3; 4 * 1024 * 1024]);
            }
            let check: String = open(&path, false)
                .unwrap()
                .query_row("PRAGMA integrity_check", [], |r| r.get(0))
                .unwrap();
            assert_eq!(check, "ok");
        }
    }
}
