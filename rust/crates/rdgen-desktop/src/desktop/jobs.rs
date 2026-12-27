//! Keep the current form editable during IO. Rune supersedes stale reads when
//! the user changes tabs. Writes must always be observed, even after a tab change.
use super::{State, Workspace};
use crate::workspace::Saved;
use rune::{TextEdit, Tx};
use std::sync::mpsc::{self, Receiver, TryRecvError};

type Result<T> = std::result::Result<T, String>;

pub(super) enum Read {
    Preview(String),
    List(Vec<Saved>),
}

enum Done {
    Open(Box<Workspace>, Option<String>),
    Save(Box<Workspace>),
    Export(String, bool),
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
                self.preview = TextEdit::default();
                if let Err(error) = self.ready() {
                    self.message = Err(error);
                    return;
                }
                self.read
                    .request(self.workspace.clone(), |ws| ws.preview().map(Read::Preview));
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

    pub(super) fn open_file(&mut self, row: Saved) {
        self.task("Открывается документ…", move || {
            Ok(Done::Open(Box::new(Workspace::from_selection(&row)?), None))
        });
    }

    pub(super) fn new_file(&mut self, kind: String, id: String) {
        self.task(
            "Проверяется код документа…",
            move || {
                let mut workspace = Workspace::default();
                workspace.create_typed(&kind, &id)?;
                Ok(Done::Open(Box::new(workspace), Some(id)))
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

    pub(super) fn export(&mut self, source: Option<Saved>) {
        if source.is_none()
            && let Err(error) = self.ready()
        {
            self.message = Err(error);
            return;
        }
        enum Source {
            Form(Box<Workspace>),
            Row(Saved),
        }
        let source = match source {
            None => Source::Form(Box::new(self.workspace.clone())),
            Some(row) => Source::Row(row),
        };
        self.task(
            "Создаётся выпуск из выбранной версии…",
            move || {
                let (path, synthetic) = match source {
                    Source::Form(form) => form.export_form()?,
                    Source::Row(row) => Workspace::from_selection(&row)?.export_form()?,
                };
                Ok(Done::Export(path, synthetic))
            },
        );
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
                if created.as_deref() == Some(self.files.code.text.trim()) {
                    self.files.code = TextEdit::default();
                }
                self.workspace = *workspace;
                self.loaded(tx);
                Ok(String::new())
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
            Done::Export(path, synthetic) => {
                let profile = if synthetic {
                    "Встроенный профиль"
                } else {
                    "Шаблон из docs"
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
                Ok(Read::Preview(text)) => self.preview = TextEdit::new(text),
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
        self.message = outcome.and_then(|done| self.finish(done, generation, tx));
        true
    }
}
