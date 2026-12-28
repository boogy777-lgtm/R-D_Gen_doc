//! Storage for a single isolated workspace. The journal never contains document bodies.
mod document;
pub use document::export_copy;
pub mod obsidian;
mod paths;
pub use paths::{
    checked, external_checked, external_read, is_markdown, output, read, read_limited,
    restrict_workspace, safe_name, source, workspace_only,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::NamedTempFile;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Путь недопустим или содержит ссылку")]
    Path,
    #[error("Превышено ограничение объёма данных")]
    Limit,
    #[error("Документ или каталог выпуска изменился")]
    Conflict,
    #[error("Папка занята другим экземпляром. Дождитесь окончания записи и повторите операцию")]
    Busy,
    #[error("request_id уже связан с другим заданием")]
    Reused,
    #[error("Контрольная сумма или манифест не совпадает")]
    Damaged,
    #[error("Ошибка файловой системы ({0})")]
    Io(#[from] io::Error),
    #[error("Проверьте имя файла, YAML и уникальность кода в справочнике {0}")]
    Reference(String),
    #[error("Ошибка формата журнала")]
    Journal(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, Error>;
pub fn digest(data: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(data) {
        write!(out, "{b:02x}").expect("writing to a String cannot fail");
    }
    out
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Artifact {
    pub path: String,
    pub sha256: String,
}
impl Artifact {
    pub fn new(path: String, bytes: &[u8]) -> Self {
        Self {
            path,
            sha256: digest(bytes),
        }
    }
    fn verify(&self) -> Result<()> {
        if !checked(&self.path)?.try_exists()?
            || digest(&read(&self.path, 64 * 1024 * 1024)?) != self.sha256
        {
            return Err(Error::Damaged);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub request_id: String,
    pub fingerprint: String,
    pub doc_id: String,
    pub revision: String,
    pub etag: String,
    pub template_sha256: String,
    pub template: String,
    pub missing: Vec<String>,
    pub files: BTreeMap<String, Artifact>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Artifact>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<Artifact>,
}
#[derive(Debug, Serialize, Deserialize)]
struct Record {
    state: String,
    manifest: Manifest,
}

const ROOT: &str = ".rdgen-state";

/// A cooperative OS lock serializes publishers. No stale lock ownership survives process exit.
pub struct Writer {
    _lock: File,
}
fn atomic(path: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    let dir = path.parent().ok_or(Error::Path)?;
    let mut tmp = NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(path)
    } else {
        tmp.persist_noclobber(path)
    }
    .map_err(|e| e.error)?;
    paths::sync_dir(dir)
}
fn journal(id: &str) -> String {
    format!("{ROOT}/{}.json", digest(id.as_bytes()))
}
fn record(state: &str, manifest: &Manifest) -> Result<()> {
    let path = checked(&journal(&manifest.request_id))?;
    let data = serde_json::to_vec(&serde_json::json!({"state":state,"manifest":manifest}))?;
    atomic(&path, &data, true)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    Unknown,
    Pending,
    Failed,
    Completed(Box<Manifest>),
}

/// Locate the last journal entry for a card, including a job whose response
/// was lost. Do not trust a recorded success without checking its artifacts.
/// Direct lookups remain constant-time even in a long-lived workspace.
pub fn document_status(doc_id: &str, request_id: Option<&str>) -> Result<Option<(String, Status)>> {
    let root = checked(ROOT)?;
    if !root.try_exists()? {
        return Ok(None);
    }
    let mut candidates = Vec::new();
    if let Some(id) = request_id {
        let path = journal(id);
        if checked(&path)?.try_exists()? {
            candidates.push((None, path));
        }
    } else {
        for entry in fs::read_dir(root)? {
            let item = entry?;
            let name = item.file_name();
            let Some(name) = name.to_str().filter(|name| {
                name.strip_suffix(".json").is_some_and(|stem| {
                    stem.len() == 64 && stem.bytes().all(|b| b.is_ascii_hexdigit())
                })
            }) else {
                continue;
            };
            if candidates.len() >= 8192 {
                return Err(Error::Limit);
            }
            let path = format!("{ROOT}/{name}");
            let time = checked(&path)?.metadata()?.modified()?;
            candidates.push((Some(time), path));
        }
        candidates.sort_unstable();
    }
    let mut budget = 32 * 1024 * 1024_usize;
    for (_, path) in candidates.into_iter().rev() {
        let bytes = read(&path, 1024 * 1024)?;
        budget = budget.checked_sub(bytes.len()).ok_or(Error::Limit)?;
        let rec: Record = serde_json::from_slice(&bytes)?;
        let m = rec.manifest;
        if m.doc_id != doc_id {
            continue;
        }
        if journal(&m.request_id) != path || request_id.is_some_and(|id| id != m.request_id) {
            return Err(Error::Damaged);
        }
        let state = status(&m.request_id, &m.fingerprint)?;
        if let Status::Completed(ref verified) = state
            && verified.doc_id != doc_id
        {
            return Err(Error::Damaged);
        }
        return Ok(Some((m.request_id, state)));
    }
    Ok(None)
}

pub fn status(id: &str, fingerprint: &str) -> Result<Status> {
    let file = journal(id);
    if !checked(&file)?.try_exists()? {
        return Ok(Status::Unknown);
    }
    let rec: Record = serde_json::from_slice(&read(&file, 1024 * 1024)?)?;
    let m = rec.manifest;
    if m.request_id != id || m.fingerprint != fingerprint {
        return Err(Error::Reused);
    }
    match rec.state.as_str() {
        "failed" => return Ok(Status::Failed),
        "pending" | "completed" => {}
        _ => return Err(Error::Damaged),
    }
    let md = m.files.get("md").ok_or(Error::Damaged)?;
    if let Some(old) = &m.backup {
        // A missing backup is only recoverable if the original bytes still exist.
        if rec.state == "pending"
            && digest(&source(&md.path)?) == old.sha256
            && (old.sha256 != md.sha256 || !checked(&old.path)?.try_exists()?)
        {
            return Ok(Status::Pending);
        }
        old.verify()?;
    } else if md.path.starts_with("docs/") {
        // First save has neither a previous version nor a release folder.
        // A crash after the no-clobber rename is recoverable by checking
        // the Markdown digest already present in the pending journal.
        check_first_save(&m, md)?;
        if rec.state == "pending" && !checked(&md.path)?.try_exists()? {
            return Ok(Status::Pending);
        }
    } else {
        let (dir, _) = md.path.rsplit_once('/').ok_or(Error::Damaged)?;
        if !checked(dir)?.try_exists()? && rec.state == "pending" {
            return Ok(Status::Pending);
        }
        let receipt = format!("{dir}/manifest.json");
        if !checked(&receipt)?.try_exists()?
            || serde_json::from_slice::<Manifest>(&read(&receipt, 1024 * 1024)?)? != m
        {
            return Err(Error::Damaged);
        }
    }
    for file in m.files.values().chain(&m.images) {
        file.verify()?
    }
    Ok(Status::Completed(Box::new(m)))
}

fn check_first_save(m: &Manifest, md: &Artifact) -> Result<()> {
    if !safe_name(&m.doc_id)
        || md.path != format!("docs/{}.md", m.doc_id)
        || m.files.len() != 1
        || !m.images.is_empty()
        || m.template != "draft"
    {
        return Err(Error::Damaged);
    }
    Ok(())
}

pub fn backup_path(id: &str) -> String {
    format!("{ROOT}/{}.before.md", digest(id.as_bytes()))
}

pub const MAX_IMAGE: u64 = 8 * 1024 * 1024;

pub struct Publication<'a> {
    pub manifest: &'a Manifest,
    pub md: &'a [u8],
    pub docx: Option<&'a [u8]>,
    pub images: &'a BTreeMap<String, Artifact>,
    pub input: Option<&'a Artifact>,
}

impl Writer {
    pub fn acquire() -> Result<Self> {
        Self::acquire_for(Duration::from_secs(5))
    }

    /// The first process seeds two databases and 113 Obsidian files while it
    /// owns this lock. Allow a concurrent initializer to wait for that work
    /// without extending the wait for interactive publishers.
    pub fn acquire_for_initialization() -> Result<Self> {
        Self::acquire_for(Duration::from_secs(20))
    }

    fn acquire_for(wait: Duration) -> Result<Self> {
        fs::create_dir_all(checked(ROOT)?)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(checked(&format!("{ROOT}/writer.lock"))?)?;
        // Never block a GUI worker indefinitely behind another editor.
        // This bounds advisory contention, not the OS network driver's I/O.
        let deadline = Instant::now() + wait;
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(Self { _lock: lock }),
                Err(TryLockError::Error(e)) => return Err(e.into()),
                Err(TryLockError::WouldBlock) if Instant::now() >= deadline => {
                    return Err(Error::Busy);
                }
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    pub fn publish(
        &self,
        job: Publication<'_>,
        recheck: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let m = job.manifest;
        let md = m.files.get("md").ok_or(Error::Damaged)?;
        if job.images.len() != m.images.len()
            || digest(job.md) != md.sha256
            || m.files.get("docx").map(|f| f.sha256.clone()) != job.docx.map(digest)
        {
            return Err(Error::Damaged);
        }
        if let Status::Completed(_) = status(&m.request_id, &m.fingerprint)? {
            return Err(Error::Conflict);
        }
        record("pending", m)?;
        let result = if let Some(old) = &m.backup {
            self.update(&job, old, md, recheck)
        } else if md.path.starts_with("docs/") {
            check_first_save(m, md)?;
            if job.input.is_some() {
                return Err(Error::Path);
            }
            recheck().and_then(|()| self.create_document(&m.doc_id, job.md).map(|_| ()))
        } else {
            self.create(&job, md, recheck)
        };
        // A crash or error between rename and this write is recoverable from the receipt.
        if result.is_ok() {
            record("completed", m)?;
        } else if matches!(status(&m.request_id, &m.fingerprint), Ok(Status::Pending)) {
            record("failed", m)?;
        }
        result
    }

    fn create(
        &self,
        job: &Publication<'_>,
        md: &Artifact,
        recheck: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let m = job.manifest;
        let (dir, _) = md.path.rsplit_once('/').ok_or(Error::Path)?;
        let target = output(dir)?;
        let parent = target.parent().ok_or(Error::Path)?;
        fs::create_dir_all(parent)?;
        let stage = tempfile::Builder::new()
            .prefix(".rdgen-")
            .tempdir_in(parent)?;
        for (ext, file) in &m.files {
            if !safe_name(&m.doc_id) || file.path != format!("{dir}/{}.{ext}", m.doc_id) {
                return Err(Error::Path);
            }
            let data = match ext.as_str() {
                "md" => job.md,
                "docx" => job.docx.ok_or(Error::Damaged)?,
                _ => return Err(Error::Path),
            };
            let path = stage.path().join(format!("{}.{ext}", m.doc_id));
            atomic(&path, data, false)?;
            if digest(&fs::read(path)?) != file.sha256 {
                return Err(Error::Damaged);
            }
        }
        // Keep Markdown links portable. A changed attachment invalidates
        // the entire staged release before the directory rename.
        for ((relative, source), target) in job.images.iter().zip(&m.images) {
            if !relative.split('/').all(safe_name)
                || target.path != format!("{dir}/{relative}")
                || source.sha256 != target.sha256
            {
                return Err(Error::Path);
            }
            let bytes = read(&source.path, MAX_IMAGE)?;
            if digest(&bytes) != target.sha256 {
                return Err(Error::Conflict);
            }
            let path = stage.path().join(relative);
            fs::create_dir_all(path.parent().ok_or(Error::Path)?)?;
            atomic(&path, &bytes, false)?;
            if digest(&fs::read(path)?) != target.sha256 {
                return Err(Error::Damaged);
            }
        }
        atomic(
            &stage.path().join("manifest.json"),
            &serde_json::to_vec(m)?,
            false,
        )?;
        recheck()?;
        // A large release may take long enough for an earlier source image
        // to change while the remaining files or the manifest are staged.
        for image in job.images.values() {
            if digest(&read(&image.path, MAX_IMAGE)?) != image.sha256 {
                return Err(Error::Conflict);
            }
        }
        if let Some(input) = job.input {
            if digest(&source(&input.path)?) != input.sha256 {
                return Err(Error::Conflict);
            }
        } else if checked(&format!("docs/{}.md", m.doc_id))?.try_exists()? {
            return Err(Error::Conflict);
        }
        output(dir)?;
        paths::publish_dir(stage.path(), &target)
    }

    fn update(
        &self,
        job: &Publication<'_>,
        old: &Artifact,
        md: &Artifact,
        recheck: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        if !md.path.starts_with("docs/")
            || job.docx.is_some()
            || !job.images.is_empty()
            || old.path != backup_path(&job.manifest.request_id)
            || job
                .input
                .is_none_or(|i| i.path != md.path || i.sha256 != old.sha256)
        {
            return Err(Error::Path);
        }
        let bytes = source(&md.path)?;
        if digest(&bytes) != old.sha256 {
            return Err(Error::Conflict);
        }
        let backup = checked(&old.path)?;
        if !backup.try_exists()? {
            atomic(&backup, &bytes, false)?
        }
        old.verify()?;
        let dest = checked(&md.path)?;
        let dir = dest.parent().ok_or(Error::Path)?;
        let mut stage = NamedTempFile::new_in(dir)?;
        stage.write_all(job.md)?;
        stage.as_file().sync_all()?;
        if digest(&fs::read(stage.path())?) != md.sha256 {
            return Err(Error::Damaged);
        }
        recheck()?;
        if digest(&source(&md.path)?) != old.sha256 {
            return Err(Error::Conflict);
        }
        stage.persist(&dest).map_err(|e| e.error)?;
        paths::sync_dir(dir)
    }
}
