//! Create a compatible C# workspace database or seed its empty catalogs.
//! The private Rust recovery database is managed separately by recovery.
use super::{Error, check_integrity, check_objects, check_schema, ensure_available, publish};
use rusqlite::{Connection, ErrorCode, OpenFlags, TransactionBehavior, config::DbConfig};
use std::{fs, io, path::Path, time::Duration};
use tempfile::NamedTempFile;

/// Number of rows added, not total catalog sizes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SeedReport {
    pub created: bool,
    pub doc_types: usize,
    pub departments: usize,
}

/// The caller selects the workspace and holds its writer lock across all
/// bootstrap steps. Never open a missing destination with SQLITE_OPEN_CREATE.
pub fn bootstrap(path: &Path) -> Result<SeedReport, Error> {
    prepare(path).map_err(|error| match &error {
        Error::Database(e) => match e.sqlite_error_code() {
            Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => Error::Integrity,
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Error::Busy,
            Some(ErrorCode::PermissionDenied | ErrorCode::ReadOnly | ErrorCode::CannotOpen) => {
                Error::Access
            }
            _ => error,
        },
        Error::File(e) if e.kind() == io::ErrorKind::PermissionDenied => Error::Access,
        _ => error,
    })
}

fn prepare(path: &Path) -> Result<SeedReport, Error> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => Err(Error::Occupied),
        // SQLite considers a zero-length file to be a new database. It may
        // instead be a truncated user file. Only our temporary file starts empty.
        Ok(meta) if meta.len() < 100 => Err(Error::Integrity),
        Ok(_) => initialize(path, false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            ensure_available(path)?;
            let tmp = NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))?;
            let report = initialize(tmp.path(), true)?;
            publish(tmp, path)?;
            Ok(report)
        }
        Err(e) => Err(e.into()),
    }
}

fn initialize(path: &Path, created: bool) -> Result<SeedReport, Error> {
    let mut db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    db.execute_batch("PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // DocumentSchema does not stamp the SQLite header. Do not silently adopt
    // a recovery store, another application, or a future schema revision.
    let id: i32 = tx.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let version: i32 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if (id, version) != (0, 0) {
        return Err(Error::Version);
    }
    if created {
        tx.execute_batch(include_str!("schema.sql"))?;
    } else {
        check_objects(&tx)?;
        check_integrity(&tx)?;
        // The only additive migration in C# DocumentSchema.ApplyMigrations.
        // Validation below must succeed before it can be committed.
        if !tx
            .prepare("SELECT 1 FROM pragma_table_info('documents') WHERE name='footer_text'")?
            .exists([])?
        {
            tx.execute_batch("ALTER TABLE documents ADD COLUMN footer_text TEXT")?;
        }
    }
    check_schema(&tx)?;
    let report = seed(&tx, created)?;
    if created || report.doc_types + report.departments > 0 {
        check_integrity(&tx)?;
    }
    tx.commit()?;
    db.close().map_err(|(_, e)| e)?;
    Ok(report)
}

fn seed(db: &Connection, created: bool) -> Result<SeedReport, Error> {
    let mut report = SeedReport {
        created,
        ..SeedReport::default()
    };
    // Treat empty or dash-only placeholders like SeedIfEmptyAsync for the
    // emptiness test. Preserve them in place: a cleanup must not delete user
    // rows. A pre-existing code always wins over a built-in value.
    if !db
        .prepare(
            "SELECT 1 FROM doc_type_registry
                    WHERE trim(code, '-') <> '' AND trim(label_ru, '-') <> ''",
        )?
        .exists([])?
    {
        report.doc_types = db.execute(include_str!("seed_types.sql"), [])?;
    }
    if !db
        .prepare(
            "SELECT 1 FROM org_structure
                    WHERE trim(domain, '-') <> '' AND trim(position, '-') <> ''",
        )?
        .exists([])?
    {
        report.departments = db.execute(include_str!("seed_departments.sql"), [])?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{self, Command};

    #[test]
    fn crash_before_publication_or_seed_commit_is_retryable() {
        let path = Path::new("template.db");
        const CHILD: &str = "RDGEN_SEED_TEST";
        if let Ok(phase) = std::env::var(CHILD) {
            // Exit without running destructors, leaving an unpublished temporary
            // file or SQLite transaction for the next process to recover.
            if phase == "new" {
                let staged = NamedTempFile::new_in(".").unwrap();
                initialize(staged.path(), true).unwrap();
                process::exit(86);
            }
            let mut db = Connection::open(path).unwrap();
            db.execute_batch("PRAGMA cache_size=1").unwrap();
            let tx = db
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .unwrap();
            seed(&tx, false).unwrap();
            process::exit(86);
        }
        for phase in ["new", "existing"] {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join(path);
            if phase == "existing" {
                Connection::open(&target)
                    .unwrap()
                    .execute_batch(include_str!("schema.sql"))
                    .unwrap();
            }
            let status = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "bootstrap::tests::crash_before_publication_or_seed_commit_is_retryable",
                ])
                .env(CHILD, phase)
                .current_dir(dir.path())
                .status()
                .unwrap();
            assert_eq!(status.code(), Some(86));
            assert_eq!(target.exists(), phase == "existing");
            let report = bootstrap(&target).unwrap();
            assert_eq!(report.created, phase == "new");
            assert_eq!((report.doc_types, report.departments), (34, 45));
            assert_eq!(crate::inspect(&target).unwrap().len(), 8);
        }
    }
}
