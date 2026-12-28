//! Startup orchestration for a single workspace, shared by both composition roots.
//! No application settings may redirect a write to an external C# installation.
use std::{env, fs, path::Path};
use storage::{Writer, obsidian};

pub const RECOVERY: &str = ".rdgen-state/recovery.db";
pub const TEMPLATE: &str = "template.db";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Рабочая папка недоступна. Проверьте путь и права записи. {0}")]
    Folder(#[from] std::io::Error),
    #[error("Не удалось подготовить рабочую папку. {0}")]
    Storage(#[from] storage::Error),
    #[error("{0} · {1}. Сохраните исходные файлы и проверьте копию базы.")]
    Database(&'static str, #[source] draft_db::Error),
}

/// Only at process entry, before starting any thread. All storage operations
/// below (including subsequent edits) use this one, immutable working directory.
pub fn select(root: &Path, create: bool) -> Result<(), Error> {
    if create {
        // Validate existing ancestors before creating anything below them.
        for parent in root.ancestors() {
            if !parent.as_os_str().is_empty() && parent.try_exists()? {
                storage::external_checked(parent)?;
                break;
            }
        }
        if root
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(storage::Error::Path.into());
        }
        fs::create_dir_all(root)?;
    }
    storage::external_checked(root)?;
    env::set_current_dir(root)?;
    Ok(())
}

pub struct Report {
    pub seed: draft_db::SeedReport,
    pub recovery_created: bool,
    pub vault: obsidian::Report,
}

fn database(name: &'static str) -> Result<std::path::PathBuf, Error> {
    let path = storage::checked(name)?;
    let exists = path.try_exists()?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = storage::checked(&format!("{name}{suffix}"))?;
        if !exists && sidecar.try_exists()? {
            return Err(Error::Database(name, draft_db::Error::Occupied));
        }
    }
    Ok(path)
}

/// Serialize the complete sequence with all publishers. No completion flag:
/// following interruption the next scan derives missing work from durable data.
pub fn initialize() -> Result<Report, Error> {
    let writer = Writer::acquire_for_initialization()?;
    let template = database(TEMPLATE)?;
    let recovery = database(RECOVERY)?;
    let seed = draft_db::bootstrap(&template).map_err(|e| Error::Database(TEMPLATE, e))?;
    let recovery_created =
        draft_db::recovery::initialize(&recovery).map_err(|e| Error::Database(RECOVERY, e))?;
    let vault = writer.provision_index()?;
    Ok(Report {
        seed,
        recovery_created,
        vault,
    })
}

/// Check an already initialized workspace without opening a writer, seeding
/// catalogs or repairing damage. The caller chooses when writes are allowed.
pub fn verify_existing() -> Result<(), Error> {
    let template = database(TEMPLATE)?;
    let recovery = database(RECOVERY)?;
    draft_db::inspect(&template).map_err(|e| Error::Database(TEMPLATE, e))?;
    draft_db::recovery::verify_read_only(&recovery).map_err(|e| Error::Database(RECOVERY, e))?;
    Ok(())
}
