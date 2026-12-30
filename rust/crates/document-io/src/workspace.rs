//! One live form, tied to the version the user opened. An export worker owns a
//! clone. Its result never replaces the live document or clears its dirty flag.
use crate::{Prepared, Target, open, prepare, preview, template};
use document_core::{ChangeSet, Command, Document};
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use storage::{Artifact, Writer, digest};

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug)]
pub struct Saved {
    pub doc_type: String,
    pub status: String,
    pub department: String,
    pub sha256: Option<String>,
    pub path: String,
    pub id: String,
    pub title: String,
    pub revision: String,
    pub date: String,
    pub updated: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Origin {
    file: Artifact,
    profile: String,
}

#[derive(Clone)]
pub struct Workspace {
    doc: Document,
    origin: Option<Origin>,
    dirty: bool,
}

pub struct WordExport {
    pub path: String,
    pub synthetic: bool,
    pub draft: bool,
}

impl Default for Workspace {
    fn default() -> Self {
        Self {
            doc: Document::new("ST", "ST-001").expect("built-in ST"),
            origin: None,
            dirty: false,
        }
    }
}

fn message(err: impl std::fmt::Display) -> String {
    err.to_string()
}

// Display modification times in UTC. A missing timestamp must never
// suppress a damaged file or bypass the content fingerprint on open.
fn updated_utc(time: SystemTime) -> Option<String> {
    let seconds = i64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    let utc = time::OffsetDateTime::from_unix_timestamp(seconds).ok()?;
    Some(format!(
        "{} {:02}:{:02}:{:02}",
        utc.date(),
        utc.hour(),
        utc.minute(),
        utc.second()
    ))
}

fn next_id() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!(
        "gui-{}-{}-{}",
        time.as_nanos(),
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

/// Shared free-code lookup. File name and embedded identifier both reserve
/// a number. The suggestion never creates or locks a file.
pub fn suggestion(
    doc: &Document,
    kind: &str,
    department: Option<&str>,
    files: &[Saved],
    reserve_current: bool,
) -> String {
    let mut taken = std::collections::BTreeSet::new();
    if reserve_current {
        taken.insert(doc.doc_id().to_uppercase());
    }
    for row in files {
        taken.insert(row.id.to_uppercase());
        if let Some(stem) = std::path::Path::new(&row.path).file_stem() {
            taken.insert(stem.to_string_lossy().to_uppercase());
        }
    }
    (1..)
        .map(|seq| doc.proposed_id(kind, department, seq))
        .find(|id| !taken.contains(&id.to_uppercase()))
        .expect("one free code")
}

impl Workspace {
    pub fn document(&self) -> &Document {
        &self.doc
    }
    pub fn dirty(&self) -> bool {
        self.dirty
    }
    pub fn path(&self) -> Option<&str> {
        self.origin.as_ref().map(|o| o.file.path.as_str())
    }

    pub fn apply(&mut self, cmd: Command) -> Result<ChangeSet> {
        let changes = self.doc.apply_form(cmd).map_err(message)?;
        self.dirty = true;
        Ok(changes)
    }

    pub fn preview(&self) -> Result<String> {
        preview(&self.doc).map_err(message)
    }

    pub fn validate(&self) -> Vec<String> {
        match crate::validate(&self.doc) {
            Ok(missing) => missing.into_iter().map(String::from).collect(),
            Err(err) => vec![message(err)],
        }
    }

    pub fn create(&mut self, id: &str) -> Result<()> {
        self.create_typed("ST", id)
    }

    pub fn create_typed(&mut self, kind: &str, id: &str) -> Result<()> {
        if !storage::safe_name(id) || !storage::safe_name(&format!("{id}.docx")) {
            return Err("Проверьте код документа и допустимую длину имени файла.".into());
        }
        let doc = Document::new(kind, id).map_err(message)?;
        let dest = storage::checked(&format!("docs/{id}.md")).map_err(message)?;
        if dest.try_exists().map_err(message)? {
            return Err(
                "Код уже занят. Откройте документ из списка или выберите другой код.".into(),
            );
        }
        *self = Self {
            doc,
            origin: None,
            dirty: true,
        };
        Ok(())
    }

    fn from_disk(path: &str) -> Result<Self> {
        if !path.starts_with("docs/") || path.matches('/').count() != 1 {
            return Err("Выберите Markdown в каталоге docs.".into());
        }
        let profile = template().map_err(message)?;
        let (doc, _, file) = open(path, &profile).map_err(message)?;
        Ok(Self {
            doc,
            origin: Some(Origin {
                file,
                profile: profile.digest,
            }),
            dirty: false,
        })
    }

    /// Read and validate the same bytes rather than checking a path and
    /// opening it a second time after another process may have replaced it.
    pub fn from_selection(row: &Saved) -> Result<Self> {
        let expected = row
            .sha256
            .as_ref()
            .ok_or("Проверьте файл и обновите список клавишей F5.")?;
        let loaded = Self::from_disk(&row.path)
            .map_err(|error| format!("{error} Обновите список клавишей F5."))?;
        if loaded
            .origin
            .as_ref()
            .is_none_or(|o| &o.file.sha256 != expected)
        {
            return Err("Файл изменён. Нажмите F5 и выберите нужную версию.".into());
        }
        Ok(loaded)
    }

    pub fn open(&mut self, path: &str) -> Result<()> {
        *self = Self::from_disk(path)?;
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<Saved>> {
        let dir = storage::checked("docs").map_err(message)?;
        if !dir.try_exists().map_err(message)? {
            return Ok(vec![]);
        }
        let mut files = Vec::new();
        let profile = template().map_err(message)?;
        let mut budget = 64 * 1024 * 1024_u64;
        for entry in fs::read_dir(dir).map_err(message)? {
            let entry = entry.map_err(message)?;
            let name = entry.file_name();
            let Some(name) = name.to_str().filter(|n| storage::is_markdown(n)) else {
                continue;
            };
            let path = format!("docs/{name}");
            if storage::workspace_only() {
                if files.len() >= 2048 {
                    return Err(message(storage::Error::Limit));
                }
                let size = storage::checked(&path)
                    .map_err(message)?
                    .metadata()
                    .map_err(message)?
                    .len();
                budget = budget
                    .checked_sub(size)
                    .ok_or_else(|| message(storage::Error::Limit))?;
            }
            let modified = entry.metadata().and_then(|m| m.modified()).ok();
            let updated = modified.and_then(updated_utc).unwrap_or_default();
            let entry = match open(&path, &profile) {
                Ok((doc, _, file)) => Saved {
                    doc_type: doc.doc_type().into(),
                    status: doc.meta("status").into(),
                    department: doc.meta("department").into(),
                    sha256: Some(file.sha256),
                    id: doc.doc_id().into(),
                    title: doc.title().into(),
                    revision: doc.revision().into(),
                    date: doc.meta("effective_date").into(),
                    updated,
                    path,
                },
                // A damaged neighbour must neither disappear silently nor hide other files.
                Err(err) => Saved {
                    doc_type: String::new(),
                    status: String::new(),
                    department: String::new(),
                    sha256: None,
                    id: name.into(),
                    title: format!("Ошибка чтения · {err}"),
                    revision: String::new(),
                    date: String::new(),
                    updated,
                    path,
                },
            };
            files.push((modified, entry));
        }
        files.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.path.cmp(&y.path)));
        Ok(files.into_iter().map(|(_, row)| row).collect())
    }

    fn check_origin(&self, profile: &crate::Catalog) -> Result<Option<&Artifact>> {
        let Some(origin) = &self.origin else {
            return Ok(None);
        };
        if origin.profile != profile.digest
            || digest(&storage::source(&origin.file.path).map_err(message)?) != origin.file.sha256
        {
            return Err(
                "Документ или шаблон изменён. Скопируйте свои правки и перечитайте файл.".into(),
            );
        }
        Ok(Some(&origin.file))
    }

    fn ensure_images_bound(&self) -> Result<()> {
        if self.origin.is_none() && self.doc.imported_source().is_some() {
            word::visit_images(&self.preview()?, |_| {
                Err("У копии есть ссылки на изображения. Чтобы не подставить одноимённый файл, выберите «Файл» → «Импортировать с изображениями…». Текущие правки можно экспортировать в Markdown.".into())
            })?;
        }
        Ok(())
    }

    pub fn save(&mut self) -> Result<String> {
        self.ensure_images_bound()?;
        let writer = Writer::acquire().map_err(message)?;
        let profile = template().map_err(message)?;
        let file = if let Some(input) = self.check_origin(&profile)? {
            if !self.dirty {
                return Ok(input.path.clone());
            }
            let id = next_id();
            let job = prepare(
                &id,
                digest(id.as_bytes()),
                &self.doc,
                Some(input),
                &profile,
                Target::Update,
            )
            .map_err(message)?;
            job.publish(&writer).map_err(message)?;
            job.manifest.files["md"].clone()
        } else {
            writer
                .create_document(self.doc.doc_id(), self.preview()?.as_bytes())
                .map_err(message)?
        };
        // Rebase future YAML edits on exactly the bytes saved. Never adopt an
        // intervening external edit as the user's own successful save.
        let saved = Self::from_disk(&file.path)?;
        if saved.doc != self.doc || saved.check_origin(&profile)? != Some(&file) {
            return Err("После записи файл изменился. Сверьте его с открытой формой.".into());
        }
        *self = saved;
        Ok(file.path)
    }

    /// Rebase edits made while a cloned workspace was saving. Never overwrite
    /// the current input with the worker's older copy or re-read a changed file.
    pub fn accept_saved(&mut self, saved: Self) -> Result<()> {
        if saved.dirty
            || saved.origin.is_none()
            || self.doc.doc_id() != saved.doc.doc_id()
            || self.doc.doc_type() != saved.doc.doc_type()
            || (self.origin.is_some() && self.path() != saved.path())
        {
            return Err("Не совпадает источник сохранённого документа. Проверьте файл.".into());
        }
        if self.doc == saved.doc {
            *self = saved;
        } else {
            self.doc =
                Document::resume(self.doc.snapshot().clone(), Some(saved.doc)).map_err(message)?;
            self.origin = saved.origin;
            self.dirty = true;
        }
        Ok(())
    }

    // Render before locking. Each destination rechecks its inputs under the writer lock.
    fn with_word<T>(&self, finish: impl FnOnce(Prepared<'_>, &Writer) -> Result<T>) -> Result<T> {
        self.ensure_images_bound()?;
        let profile = template().map_err(message)?;
        let input = self.check_origin(&profile)?;
        let id = next_id();
        let job = prepare(
            &id,
            digest(id.as_bytes()),
            &self.doc,
            input,
            &profile,
            Target::FormWord,
        )
        .map_err(message)?;
        let writer = Writer::acquire().map_err(message)?;
        finish(job, &writer)
    }

    pub fn export_word(&self) -> Result<WordExport> {
        self.with_word(|job, writer| {
            job.publish(writer).map_err(message)?;
            Ok(WordExport {
                path: job.manifest.files["docx"].path.clone(),
                synthetic: matches!(job.manifest.template.as_str(), "minimal" | "synthetic"),
                draft: !job.manifest.missing.is_empty(),
            })
        })
    }

    pub fn export_form(&self) -> Result<(String, bool)> {
        let word = self.export_word()?;
        Ok((word.path, word.synthetic))
    }

    pub fn export_saved(&self, path: &str) -> Result<(String, bool)> {
        Self::from_disk(path)?.export_form()
    }
}

/// Persistence DTO only. Never deserialize into the live model directly.
/// A partial line need not be valid Markdown, so keep the parsed structure
/// and original source separately until publication succeeds.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    data: document_core::Snapshot,
    baseline: Option<String>,
    origin: Option<Origin>,
}

impl Workspace {
    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            data: self.doc.snapshot().clone(),
            baseline: self.doc.imported_source().map(|(raw, _)| raw.into()),
            origin: self.origin.clone(),
        }
    }

    pub fn recover(checkpoint: Checkpoint) -> Result<Self> {
        let origin = checkpoint.origin;
        let baseline = match (&origin, checkpoint.baseline) {
            (Some(source), Some(raw))
                if source.file.path.starts_with("docs/")
                    && storage::is_markdown(&source.file.path)
                    && source.file.path.matches('/').count() == 1
                    && digest(raw.as_bytes()) == source.file.sha256 =>
            {
                storage::checked(&source.file.path).map_err(message)?;
                Some(markdown::decode(&raw).map_err(message)?)
            }
            (None, Some(raw)) => Some(markdown::decode(&raw).map_err(message)?),
            (None, None) => None,
            _ => return Err("Проверьте исходный файл черновика.".into()),
        };
        let doc = Document::resume(checkpoint.data, baseline).map_err(message)?;
        Ok(Self {
            doc,
            origin,
            dirty: true,
        })
    }

    /// The caller imports a model from an isolated SQLite copy. A subsequent
    /// Markdown save must create a new file, never overwrite a namesake.
    pub fn imported(doc: Document) -> Self {
        Self {
            doc,
            origin: None,
            dirty: true,
        }
    }
}

impl Workspace {
    /// Move the exact listed version to a newly-created private folder. No unlink or overwrite.
    pub fn trash(&self, row: &Saved) -> Result<String> {
        let path = row.path.as_str();
        let name = path
            .strip_prefix("docs/")
            .filter(|name| storage::safe_name(name) && storage::is_markdown(name))
            .ok_or("Для удаления выберите документ из списка.")?;
        let expected = row
            .sha256
            .as_ref()
            .ok_or("Сначала устраните ошибку чтения документа.")?;
        let writer = Writer::acquire().map_err(message)?;
        let file = storage::checked(path).map_err(message)?;
        if let Some(active) = self
            .path()
            .map(storage::checked)
            .transpose()
            .map_err(message)?
            && active.try_exists().map_err(message)?
            && file.canonicalize().map_err(message)? == active.canonicalize().map_err(message)?
        {
            return Err("Сначала закройте документ или откройте другой файл.".into());
        }
        let folder = storage::checked(".rdgen-state/trash").map_err(message)?;
        fs::create_dir_all(&folder).map_err(message)?;
        let id = next_id();
        let target = folder.join(&id);
        fs::create_dir(&target).map_err(message)?;
        let dest = target.join(name);
        let move_file = || {
            if &digest(&storage::source(path).map_err(message)?) != expected {
                return Err("Файл изменён. Обновите список и проверьте новую версию.".to_string());
            }
            fs::rename(&file, &dest).map_err(|e| {
                format!("Не удалось переместить файл. Закройте его и проверьте права записи. {e}")
            })
        };
        if let Err(e) = move_file() {
            let _ = fs::remove_dir(&target);
            return Err(e);
        }
        // Non-cooperating editors may replace a file after the first hash.
        // Leave the moved version intact even when recovery succeeds.
        let moved = format!(".rdgen-state/trash/{id}/{name}");
        let bytes = storage::read(&moved, 8 * 1024 * 1024)
            .map_err(|e| format!("Проверьте перемещённый файл {moved}. {e}"))?;
        if &digest(&bytes) != expected {
            return Err(if writer.create_markdown(path, &bytes).is_ok() {
                format!("Файл изменился при переносе и восстановлен. Нажмите F5. Копия — {moved}")
            } else {
                format!("Файл изменился при переносе. Сверьте {moved} и {path}, затем нажмите F5.")
            });
        }
        Ok(format!(
            "Для восстановления верните в docs файл {}",
            dest.display()
        ))
    }
}

impl Workspace {
    /// An arbitrary picker path grants read access only. Keep the original
    /// Markdown for lossless YAML patches, without persisting an external write target.
    pub fn from_picker(path: &std::path::Path) -> Result<Self> {
        if !path.is_absolute()
            || !path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("md"))
        {
            return Err("Выберите файл Markdown с расширением .md.".into());
        }
        let bytes = storage::external_read(path, 8 * 1024 * 1024)
            .map_err(|e| format!("Проверьте доступ к файлу и его размер до 8 МиБ. {e}"))?;
        let source =
            std::str::from_utf8(&bytes).map_err(|_| "Откройте копию в кодировке UTF-8.")?;
        let doc = markdown::decode(source)
            .map_err(|e| format!("Проверьте заголовок YAML и разделы документа. {e}"))?;
        Ok(Self::imported(doc))
    }

    /// The explicit import action may read *only* images relative to the selected
    /// Markdown. Validate all attachments before creating anything in the vault.
    pub fn import_bundle(path: &std::path::Path) -> Result<Self> {
        let copy = Self::from_picker(path)?;
        let base = path.parent().ok_or("Укажите файл Markdown.")?;
        let source = copy.doc.original().ok_or("Проверьте исходный Markdown.")?;
        let mut images = std::collections::BTreeMap::new();
        let mut remaining = 32_usize * 1024 * 1024;
        word::visit_images(source, |url| {
            let relative = crate::image_path(url)?;
            if images.contains_key(&relative) {
                return Ok(());
            }
            if images.len() >= 128 {
                return Err("Для импорта выберите не более 128 изображений.".into());
            }
            let bytes = storage::external_read(&base.join(&relative), storage::MAX_IMAGE)
                .map_err(|e| format!("Проверьте файл {relative} рядом с исходным Markdown. {e}"))?;
            remaining = remaining
                .checked_sub(bytes.len())
                .ok_or("Суммарный размер изображений превышает 32 МиБ.")?;
            word::validate_raster(&bytes).map_err(|e| format!("{relative} — {e}"))?;
            images.insert(relative, bytes);
            Ok(())
        })?;
        let writer = Writer::acquire().map_err(message)?;
        let file = writer
            .import_document(copy.doc.doc_id(), source.as_bytes(), &images)
            .map_err(|e| {
                format!("Проверьте доступ к docs, код документа и совпадения имён вложений. {e}")
            })?;
        let saved = Self::from_disk(&file.path)?;
        if saved.origin.as_ref().is_none_or(|o| o.file != file) {
            return Err("После импорта файл изменился. Обновите список документов.".into());
        }
        Ok(saved)
    }

    /// Returns true for a Word draft with missing required fields.
    pub fn export_copy(&self, path: &std::path::Path, word: bool) -> Result<bool> {
        let expected = if word { "docx" } else { "md" };
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(expected))
        {
            return Err(format!("Выберите новое имя с расширением .{expected}."));
        }
        if path.try_exists().map_err(message)? {
            return Err("Файл уже существует. Выберите другое имя или папку.".into());
        }
        let (bytes, draft) = if word {
            self.with_word(|job, _| {
                let current = template().map_err(message)?;
                if &current != job.profile {
                    return Err("Шаблон изменился. Повторите выпуск.".into());
                }
                self.check_origin(&current)?;
                for image in job.images.values() {
                    if digest(&storage::read(&image.path, storage::MAX_IMAGE).map_err(message)?)
                        != image.sha256
                    {
                        return Err("Изображение изменилось. Повторите выпуск.".into());
                    }
                }
                let bytes = job.binary.ok_or("Проверьте настройки Word.")?;
                Ok((bytes, !job.manifest.missing.is_empty()))
            })?
        } else {
            (self.preview()?.into_bytes(), false)
        };
        storage::export_copy(path, &bytes)
            .map_err(|e| format!("Выберите свободное имя в доступной для записи папке. {e}"))?;
        Ok(draft)
    }
}
