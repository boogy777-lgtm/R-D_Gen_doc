//! Keep the current form editable during IO. Rune supersedes stale reads when
//! the user changes tabs. Writes must always be observed, even after a tab change.
use super::{State, Workspace};
use crate::workspace::Saved;
use rune::{TextEdit, Tx};
use std::sync::mpsc::{self, Receiver, TryRecvError};

type Result<T> = std::result::Result<T, String>;

pub(super) enum Read {
    Preview(u64, String),
    List(Vec<Saved>),
}

enum Source {
    Form(Box<Workspace>),
    Row(Box<Saved>),
}

impl Source {
    fn load(self) -> Result<Workspace> {
        match self {
            Self::Form(form) => Ok(*form),
            Self::Row(row) => Workspace::from_selection(&row),
        }
    }
}

enum Done {
    Open(Box<Workspace>, Option<(String, bool)>),
    Save(Box<Workspace>),
    Export(document_io::workspace::WordExport),
    Copy(String, bool),
    Preferences,
    Validate(Vec<String>),
    Trash(String),
}

pub(super) struct Job {
    pub(super) status: &'static str,
    generation: u64,
    result: Receiver<Result<Done>>,
}

impl State {
    pub(super) fn refresh_tab(&mut self) {
        self.read.cancel();
        match self.tab {
            2 => {
                self.files.replace(Vec::new());
                self.read
                    .request((), |()| Workspace::default().list().map(Read::List));
            }
            3 => {
                let generation = self.drafts.generation;
                if self.preview_revision == Some(generation) {
                    return;
                }
                self.preview = TextEdit::default();
                self.pages = Default::default();
                if let Err(error) = self.ready() {
                    self.message = Err(error);
                    return;
                }
                self.read.request(self.workspace.clone(), move |ws| {
                    ws.preview().map(|text| Read::Preview(generation, text))
                });
            }
            _ => {}
        }
    }

    fn task(&mut self, status: &'static str, work: impl FnOnce() -> Result<Done> + Send + 'static) {
        if self.job.is_some() {
            self.message = Err("Дождитесь завершения предыдущей операции.".into());
            return;
        }
        let wake = self.wake.clone();
        let (sender, result) = mpsc::channel();
        match std::thread::Builder::new()
            .name("rdgen-io".into())
            .spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                    .unwrap_or_else(|_| Err("Операция прервана. Проверьте копию на диске.".into()));
                let _ = sender.send(outcome);
                wake();
            }) {
            Ok(_) => {
                self.job = Some(Job {
                    status,
                    generation: self.drafts.generation,
                    result,
                });
                self.message = Ok(String::new());
            }
            Err(error) => self.message = Err(format!("Не удалось запустить операцию. {error}")),
        }
    }

    pub(super) fn save_config(&mut self, settings: document_io::settings::Settings) {
        self.task("Сохраняются настройки…", move || {
            for (root, default) in [
                (&settings.factory, "docs/_шаблоны"),
                (&settings.references, "docs/_справочники"),
            ] {
                if root.trim() != default {
                    let dir = std::path::Path::new(root.trim());
                    storage::external_checked(dir)
                        .map_err(|e| format!("Проверьте папку {root}. {e}"))?;
                    if !dir.is_dir() {
                        return Err(format!("Выберите папку вместо файла {root}."));
                    }
                }
            }
            settings.save()?;
            Ok(Done::Preferences)
        });
    }

    pub(super) fn import_copy(&mut self, request: super::picker::Import) {
        self.task("Открывается копия Markdown…", move || {
            let workspace = if request.with_images {
                Workspace::import_bundle(&request.path)?
            } else {
                Workspace::from_picker(&request.path)?
            };
            Ok(Done::Open(Box::new(workspace), None))
        });
    }

    pub(super) fn export_copy(
        &mut self,
        path: std::path::PathBuf,
        word: bool,
        selected: Option<Saved>,
    ) {
        let source = self.export_source(selected);
        self.task("Сохраняется копия…", move || {
            let draft = source.load()?.export_copy(&path, word)?;
            Ok(Done::Copy(path.display().to_string(), draft))
        });
    }

    pub(super) fn save_and_continue(&mut self) {
        if self.job.is_none() && self.pending.is_some() {
            let action = self.pending.take();
            self.save();
            if self.job.is_some() {
                self.after_save = action;
            }
        }
    }

    pub(super) fn open_file(&mut self, row: Saved) {
        self.task("Открывается документ…", move || {
            Ok(Done::Open(Box::new(Workspace::from_selection(&row)?), None))
        });
    }

    pub(super) fn new_file(&mut self, kind: String, id: String) {
        let proposal = self.proposed_fields(&kind, &id);
        self.task(
            "Проверяется код документа…",
            move || {
                let mut workspace = Workspace::default();
                workspace.create_typed(&kind, &id)?;
                let automatic = proposal.is_some();
                for command in proposal.unwrap_or_default() {
                    workspace.apply(command)?;
                }
                if let Some(profile) = document_io::templates::list()
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .find(|p| {
                        p.doc_type == kind
                            && p.name != "synthetic"
                            && !p.approver_role.trim().is_empty()
                    })
                {
                    workspace.apply(document_core::Command::Set {
                        field: "meta.approver_role".into(),
                        value: profile.approver_role.into(),
                    })?;
                }
                Ok(Done::Open(Box::new(workspace), Some((id, automatic))))
            },
        );
    }

    pub(super) fn trash(&mut self, row: Saved) {
        let snapshot = self.workspace.clone();
        self.task(
            "Файл переносится в архив…",
            move || snapshot.trash(&row).map(Done::Trash),
        );
    }

    pub(super) fn validate(&mut self) {
        if let Err(error) = self.ready() {
            self.message = Err(error);
            return;
        }
        let snapshot = self.workspace.clone();
        self.task(
            "Проверяются поля и шаблон…",
            move || Ok(Done::Validate(snapshot.validate())),
        );
    }

    pub(super) fn save(&mut self) {
        if let Err(error) = self.ready() {
            self.message = Err(error);
            return;
        }
        let mut snapshot = Box::new(self.workspace.clone());
        self.task("Сохраняется Markdown…", move || {
            snapshot.save()?;
            Ok(Done::Save(snapshot))
        });
    }

    fn export_source(&self, selected: Option<Saved>) -> Source {
        match selected {
            None => Source::Form(Box::new(self.workspace.clone())),
            Some(row) => Source::Row(Box::new(row)),
        }
    }

    pub(super) fn export(&mut self, source: Option<Saved>) {
        if source.is_none()
            && let Err(error) = self.ready()
        {
            self.message = Err(error);
            return;
        }
        let source = self.export_source(source);
        self.task("Создаётся документ Word…", move || {
            source.load()?.export_word().map(Done::Export)
        });
    }

    fn finish(&mut self, done: Done, generation: u64, tx: &mut Tx) -> Result<String> {
        let edited = generation != self.drafts.generation;
        match done {
            Done::Open(..) if self.pending.is_some() => {
                Err("Открытие отменено. Завершите действие в текущем документе и повторите.".into())
            }
            Done::Open(..) if edited => Err(concat!(
                "Во время открытия вы изменили форму. ",
                "Правки остались в окне. Откройте файл ещё раз."
            )
            .into()),
            Done::Validate(_) if edited => Err("Форма изменилась. Повторите проверку.".into()),
            Done::Open(workspace, created) => {
                if created
                    .as_ref()
                    .is_some_and(|(id, _)| id == self.files.code.text.trim())
                {
                    self.files.reset_code();
                }
                let imported = created.is_none() && workspace.path().is_none();
                self.workspace = *workspace;
                self.loaded(tx);
                self.automatic_code = created.is_some_and(|(_, automatic)| automatic);
                Ok(if imported {
                    "Открыта копия. Оригинал останется без изменений.".into()
                } else {
                    String::new()
                })
            }
            Done::Validate(missing) => Self::validation_message(missing),
            Done::Save(saved) => {
                self.workspace.accept_saved(*saved)?;
                let path = self.workspace.path().expect("confirmed save").to_owned();
                if self.tab == 2 {
                    self.refresh_tab();
                }
                if self.dirty() {
                    self.schedule_draft();
                    Ok(format!(
                        "Сохранено · {path}. Новые правки остаются в форме."
                    ))
                } else {
                    self.reset_draft(None, false);
                    Ok(format!("Сохранено · {path}"))
                }
            }
            Done::Trash(message) => {
                if self.tab == 2 {
                    self.refresh_tab();
                }
                Ok(message)
            }
            Done::Preferences => {
                if matches!(self.dialog, Some(super::dialogs::Sheet::Preferences)) {
                    self.dialog = None;
                    tx.focus("preferences", true);
                }
                self.reload_config();
                Ok("Настройки сохранены. Обновляются каталоги.".into())
            }
            Done::Copy(path, draft) => {
                self.word_draft = draft;
                self.release = Some(path.clone());
                self.dialog = Some(super::dialogs::Sheet::Release);
                Ok(format!("Копия сохранена · {path}"))
            }
            Done::Export(document_io::workspace::WordExport {
                path,
                synthetic,
                draft,
            }) => {
                self.word_draft = draft;
                let profile = if draft {
                    "Черновик Word. Остались незаполненные обязательные поля"
                } else if synthetic {
                    "Встроенный профиль"
                } else {
                    "Шаблон из каталога"
                };
                let message = format!("{profile} · {path}");
                self.release = Some(path);
                Ok(message)
            }
        }
    }

    pub(super) fn poll(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some(result) = self.read.take() {
            match result {
                Ok(Read::List(list)) => self.files.replace(list),
                Ok(Read::Preview(generation, text)) if self.drafts.generation == generation => {
                    self.set_preview(text);
                    self.preview_revision = Some(generation);
                }
                Ok(Read::Preview(..)) => self.refresh_tab(),
                Err(message) => self.message = Err(message),
            }
            changed = true;
        }
        let Some(job) = &self.job else { return changed };
        let outcome = match job.result.try_recv() {
            Err(TryRecvError::Empty) => return changed,
            Err(TryRecvError::Disconnected) => {
                Err("Потеряна связь с фоновым потоком. Проверьте документы на диске.".into())
            }
            Ok(result) => result,
        };
        let generation = job.generation;
        self.job = None;
        let follow = self
            .after_save
            .take()
            .filter(|_| generation == self.drafts.generation);
        self.message = outcome.and_then(|done| self.finish(done, generation, tx));
        if self.message.is_ok()
            && !self.dirty()
            && self.pending.is_none()
            && let Some(action) = follow
        {
            self.pending = Some(action);
            self.confirm(tx);
        }
        true
    }
}
