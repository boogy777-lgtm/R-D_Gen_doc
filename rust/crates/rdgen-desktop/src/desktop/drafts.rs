//! SQLite runs on one worker. Only the first edit per interval wakes it.
//! A timer requests a snapshot on the UI thread, bounded even during typing.
use super::{Action, State};
use crate::workspace::{Checkpoint, Workspace};
use apple_kit::{Button, Kit};
use document_core::Document;
use draft_db::recovery::{self, Entry};
use rune::{App, AppHandle, El, TextEdit, Tx, row, text};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bootstrap::{RECOVERY as DB, TEMPLATE as INPUT};
const INTERVAL: Duration = Duration::from_millis(500);
type Version = [u8; 32];

#[derive(Default)]
pub(super) struct Drafts {
    host: Option<rdgen_service::Host>,
    worker: Option<Sender<Job>>,
    epoch: u64,
    timer_pending: bool,
    pub(super) generation: u64,
    pub(super) entries: Vec<Entry>,
    selected: usize,
    resuming: bool,
    pub(super) source: Option<Version>,
    pub(super) status: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Form {
    buffers: BTreeMap<String, String>,
    #[serde(default)]
    selections: BTreeMap<String, (usize, usize)>,
    #[serde(default)]
    focus: Option<String>,
    #[serde(default)]
    settings: bool,
    rejected: BTreeMap<String, String>,
    active: String,
    source: Option<Version>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    document: Checkpoint,
    form: Form,
}

pub(super) struct Resumed {
    workspace: Workspace,
    form: Form,
    entry: Option<Entry>,
}

enum Job {
    Edit(u64),
    Write(Box<Snapshot>, String, u64, bool),
    Switch(Option<Entry>, Option<u64>),
    Refresh,
    Resume(Entry),
    Import(String),
    Export(Box<Document>, Option<Version>),
}

type Result<T> = std::result::Result<T, String>;

fn message(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn database() -> Result<std::path::PathBuf> {
    // Check sidecars as well as the database itself.
    for suffix in ["-wal", "-shm", "-journal"] {
        storage::checked(&format!("{DB}{suffix}")).map_err(message)?;
    }
    storage::checked(DB).map_err(message)
}

fn load(entry: Entry) -> Result<Resumed> {
    let bytes = recovery::load(&database()?, &entry).map_err(message)?;
    let snapshot: Snapshot = serde_json::from_slice(&bytes).map_err(message)?;
    let workspace = Workspace::recover(snapshot.document)?;
    if workspace.document().doc_id() != entry.code {
        return Err("Не совпадает код черновика.".into());
    }
    Ok(Resumed {
        workspace,
        form: snapshot.form,
        entry: Some(entry),
    })
}

fn import(code: &str) -> Result<Resumed> {
    let input = storage::checked(INPUT).map_err(message)?;
    let draft = draft_db::load(&input, code)
        .map_err(message)?
        .ok_or("Код не найден в копии template.db.")?;
    Ok(Resumed {
        workspace: Workspace::imported(draft.document().clone()),
        form: Form {
            source: Some(draft.fingerprint()),
            ..Default::default()
        },
        entry: None,
    })
}

fn export(doc: &Document, source: Option<Version>) -> Result<String> {
    let input = storage::checked(INPUT).map_err(message)?;
    let prior = if let Some(source) = source {
        let version = draft_db::load(&input, doc.doc_id())
            .map_err(message)?
            .filter(|d| d.fingerprint() == source)
            .ok_or("Копия template.db изменилась. Сверьте черновик.")?;
        Some(version)
    } else {
        None
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dest = format!("out/draft-{now}.db");
    std::fs::create_dir_all(storage::checked("out").map_err(message)?).map_err(message)?;
    draft_db::save_copy(
        &input,
        &storage::checked(&dest).map_err(message)?,
        doc,
        prior.as_ref(),
    )
    .map_err(message)?;
    Ok(format!("Сохранена копия базы · {dest}"))
}

// A second window can resume the same generation. Keep both versions once
// their histories diverge. Integrity errors must still stop publication.
pub(super) fn persist(
    path: &std::path::Path,
    code: &str,
    bytes: &[u8],
    prior: Option<&Entry>,
) -> Result<(Entry, bool)> {
    match recovery::save(path, prior, code, bytes) {
        Ok(next) => Ok((next, false)),
        Err(draft_db::Error::Conflict) if prior.is_some() => {
            recovery::save(path, None, code, bytes)
                .map(|next| (next, true))
                .map_err(message)
        }
        Err(error) => Err(message(error)),
    }
}

fn save(snapshot: &Snapshot, code: &str, prior: Option<&Entry>) -> Result<(Entry, bool)> {
    let bytes = serde_json::to_vec(snapshot).map_err(message)?;
    std::fs::create_dir_all(storage::checked(".rdgen-state").map_err(message)?).map_err(message)?;
    persist(&database()?, code, &bytes, prior)
}

fn refresh(app: &AppHandle<State>, active: Option<&Entry>) -> Result<()> {
    let mut entries = recovery::list(&database()?).map_err(message)?;
    entries.retain(|e| Some(e) != active);
    app.update(move |s, _| {
        if !entries.is_empty() && s.drafts.entries.is_empty() && !s.dirty() {
            s.message = Ok(format!(
                "Черновиков для восстановления · {}. Откройте «Документы».",
                entries.len()
            ));
        }
        s.drafts.entries = entries;
        s.drafts.selected = 0;
    });
    Ok(())
}

fn switch(path: &std::path::Path, active: &mut Option<Entry>, entry: Option<Entry>) -> Result<()> {
    if *active == entry {
        return Ok(());
    }
    if let Some(old) = std::mem::replace(active, entry) {
        recovery::clear(path, &old).map_err(message)?;
    }
    Ok(())
}

fn work(app: &AppHandle<State>, receiver: Receiver<Job>) {
    let mut active: Option<Entry> = None;
    let mut timer: Option<(Instant, u64)> = None;
    loop {
        let job = if let Some((deadline, epoch)) = timer {
            let time = deadline.saturating_duration_since(Instant::now());
            match receiver.recv_timeout(time) {
                Ok(job) => job,
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    timer = None;
                    app.update(move |s, _| s.capture_draft(epoch));
                    continue;
                }
            }
        } else if let Ok(job) = receiver.recv() {
            job
        } else {
            break;
        };
        let result = match job {
            Job::Edit(epoch) => {
                timer.get_or_insert((Instant::now() + INTERVAL, epoch));
                continue;
            }
            Job::Switch(entry, quit) => {
                timer = None;
                let result = database().and_then(|path| switch(&path, &mut active, entry));
                if let Some(generation) = quit && result.is_ok() {
                    app.update(move |s, tx| {
                        if s.may_finish_quit(generation) {
                            tx.quit();
                        }
                    });
                }
                result.and_then(|_| refresh(app, active.as_ref()))
            }
            Job::Write(snapshot, code, generation, quit) => save(&snapshot, &code, active.as_ref())
                .map(|(next, forked)| {
                    active = Some(next);
                    app.update(move |s, tx| {
                        if s.drafts.generation == generation {
                            s.drafts.status = "Черновик сохранён".into();
                            if forked {
                                s.message = Ok("Исходный черновик изменился. Правки сохранены отдельной копией.".into());
                                s.refresh_drafts();
                            }
                            if quit && s.may_finish_quit(generation) {
                                tx.quit();
                            }
                        }
                    })
                }),
            Job::Refresh => refresh(app, active.as_ref()),
            Job::Import(code) => import(&code).map(|d| resume(app, d)),
            Job::Resume(entry) => {
                let result = load(entry);
                app.update(move |s, tx| {
                    s.drafts.resuming = false;
                    match result {
                        Ok(d) if s.pending.is_none() => s.request(Action::Recover(Box::new(d)), tx),
                        Err(error) => s.message = Err(format!("SQLite · {error}")),
                        _ => {}
                    }
                });
                Ok(())
            }
            Job::Export(doc, source) => {
                export(&doc, source).map(|msg| app.update(move |s, _| s.message = Ok(msg)))
            }
        };
        if let Err(e) = result {
            app.update(move |s, _| {
                s.message = Err(format!("SQLite · {e}"));
                s.drafts.status = "Проверьте черновик".into();
            });
        }
    }
}

fn resume(app: &AppHandle<State>, d: Resumed) {
    app.update(move |s, tx| {
        if s.pending.is_none() {
            s.request(Action::Recover(Box::new(d)), tx);
        }
    })
}

/// Use Rune's on_ready so offline scenes never open the database.
pub(super) fn attach(app: App<State>) -> App<State> {
    let handle = app.handle();
    app.on_ready(move |_| {
        let app = handle.clone();
        let (sender, receiver) = mpsc::channel();
        let result = std::thread::Builder::new()
            .name("rdgen-drafts".into())
            .spawn(move || match bootstrap::initialize() {
                Ok(report) => {
                    let host = rdgen_service::Host::start();
                    app.update(move |s, _| {
                        match host {
                            Ok(host) => s.drafts.host = Some(host),
                            Err(e) => s.message = Err(format!("CLI и MCP недоступны · {e}")),
                        }
                        if s.startup.take().is_some() {
                            s.reload_config();
                        }
                        if s.config.current.references == "docs/_справочники" {
                            s.references.install(Ok(report.vault));
                        }
                        s.drafts.worker = Some(sender);
                        s.queue(Job::Refresh);
                        if s.dirty() {
                            s.schedule_draft();
                        }
                    });
                    work(&app, receiver);
                }
                Err(err) => app.update(move |s, _| s.startup = Some(Err(err.to_string()))),
            });
        if let Err(err) = result {
            handle.update(move |s, _| s.startup = Some(Err(err.to_string())));
        }
    })
}

impl State {
    fn queue(&mut self, job: Job) {
        if let Some(worker) = &self.drafts.worker
            && worker.send(job).is_err()
        {
            self.message = Err("Сбой автосохранения. Сохраните Markdown.".into());
        }
    }

    // A delayed SQLite completion must never close over newer input or an IO job.
    fn may_finish_quit(&self, generation: u64) -> bool {
        self.drafts.generation == generation && self.job.is_none()
    }

    pub(super) fn schedule_draft(&mut self) {
        self.drafts.generation += 1;
        self.drafts.status.clear();
        // Preserve the generation per keystroke for stale job and quit checks.
        // Never postpone the first deadline when typing continuously.
        if !self.drafts.timer_pending
            && let Some(worker) = &self.drafts.worker
        {
            if worker.send(Job::Edit(self.drafts.epoch)).is_ok() {
                self.drafts.timer_pending = true;
            } else {
                self.message = Err("Сбой автосохранения. Сохраните Markdown.".into());
            }
        }
    }

    fn capture_draft(&mut self, epoch: u64) {
        if self.drafts.epoch != epoch {
            return;
        }
        self.drafts.timer_pending = false;
        if self.dirty() {
            self.write_draft(false);
        } else {
            self.reset_draft(None, false);
        }
    }

    fn write_draft(&mut self, quit: bool) {
        let snapshot = Snapshot {
            document: self.workspace.checkpoint(),
            form: Form {
                buffers: self
                    .inputs
                    .iter()
                    .map(|(key, v)| (key.clone(), v.text.clone()))
                    .collect(),
                selections: self
                    .inputs
                    .iter()
                    .filter(|(_, field)| field.anchor != 0 || field.focus != 0)
                    .map(|(key, field)| (key.clone(), (field.anchor, field.focus)))
                    .collect(),
                focus: self.last_field.clone(),
                settings: self.tab == 1,
                rejected: self.rejected.clone(),
                active: self.active.clone(),
                source: self.drafts.source,
            },
        };
        self.queue(Job::Write(
            Box::new(snapshot),
            self.workspace.document().doc_id().into(),
            self.drafts.generation,
            quit,
        ));
    }

    pub(super) fn keep_draft(&mut self, tx: &mut Tx) {
        if self.drafts.worker.is_some() {
            self.pending = None;
            self.write_draft(true);
        } else {
            self.message = Err("Автосохранение ещё не готово.".into());
            tx.focus("cancel", true);
        }
    }

    pub(super) fn reset_draft(&mut self, entry: Option<Entry>, quit: bool) {
        self.drafts.epoch += 1;
        self.drafts.timer_pending = false;
        self.drafts.generation += 1;
        self.drafts.status.clear();
        self.queue(Job::Switch(entry, quit.then_some(self.drafts.generation)));
    }

    pub(super) fn discard_and_quit(&mut self, tx: &mut Tx) {
        if self.drafts.worker.is_some() {
            self.reset_draft(None, true);
        } else {
            tx.quit();
        }
    }

    pub(super) fn refresh_drafts(&mut self) {
        self.queue(Job::Refresh);
    }

    pub(super) fn recover_draft(&mut self, draft: Resumed, tx: &mut Tx) {
        let imported = draft.entry.is_none();
        self.workspace = draft.workspace;
        self.bind();
        // The worker refresh runs asynchronously. Drop the selected row now,
        // before any further press can queue another recovery of this record.
        self.drafts
            .entries
            .retain(|e| Some(e) != draft.entry.as_ref());
        self.drafts.selected = 0;
        self.reset_draft(draft.entry, false);
        self.drafts.source = draft.form.source;
        // Old snapshots contain every section field, newer snapshots only
        // visited fields. Restore only addresses present in this document.
        for (k, v) in draft.form.buffers {
            if let Some((id, "title" | "body")) = k.rsplit_once('.')
                && id.starts_with('s')
                && self.tree.get(id).is_some()
            {
                self.inputs.insert(k.clone(), TextEdit::default());
            }
            if let Some(field) = self.inputs.get_mut(&k) {
                *field = TextEdit::new(v);
                if let Some(&(anchor, focus)) = draft.form.selections.get(&k) {
                    field.set_selection(anchor, focus);
                }
            }
        }
        self.rejected = draft.form.rejected;
        if self.tree.get(&draft.form.active).is_some() {
            self.select_section(&draft.form.active);
            self.tree.select(&self.active);
            self.tree.reveal(&self.active, tx);
        }
        if draft.form.settings {
            self.tab = 1;
        }
        if let Some(key) = draft.form.focus.filter(|key| self.inputs.contains_key(key)) {
            tx.focus(format!("field-{key}"), true);
            self.last_field = Some(key);
        }
        self.message = Ok(if imported {
            self.schedule_draft();
            "Открыт черновик из копии template.db."
        } else {
            "Восстановлен черновик. Markdown на диске не изменялся."
        }
        .into());
    }
}

pub(super) fn controls(s: &State, k: &Kit) -> El {
    let drafts = &s.drafts;
    let entry = drafts.entries.get(drafts.selected);
    let status = entry
        .map(|e| format!("{} · {} UTC", e.code, e.created_at))
        .unwrap_or_else(|| "Нет других черновиков".into());
    row()
        .w_full()
        .gap(8.)
        .center_y()
        .child(
            text(status)
                .font(k.ty.text_small)
                .color(k.c.text_muted)
                .grow(1.)
                .min_w(0.)
                .truncate_fade(),
        )
        .child(
            Button::new("Далее")
                .disabled(drafts.entries.len() < 2)
                .on_press(|s: &mut State| {
                    if !s.drafts.entries.is_empty() {
                        s.drafts.selected = (s.drafts.selected + 1) % s.drafts.entries.len();
                    }
                })
                .build(k)
                .key("draft-next"),
        )
        .child(
            Button::new("Восстановить")
                .disabled(entry.is_none() || drafts.resuming || s.job.is_some())
                .on_press(|s: &mut State| {
                    if !s.drafts.resuming
                        && let Some(e) = s.drafts.entries.get(s.drafts.selected)
                    {
                        s.drafts.resuming = true;
                        s.queue(Job::Resume(e.clone()));
                    }
                })
                .build(k)
                .key("draft-restore"),
        )
        .child(
            Button::new("Из БД по коду")
                .disabled(s.files.code.text.trim().is_empty() || s.job.is_some())
                .on_press(|s: &mut State| s.queue(Job::Import(s.files.code.text.trim().into())))
                .build(k)
                .key("draft-import"),
        )
        .child(
            Button::new("В копию БД")
                .disabled(s.job.is_some())
                .on_press(|s: &mut State| match s.ready() {
                    Ok(()) => s.queue(Job::Export(
                        Box::new(s.workspace.document().clone()),
                        s.drafts.source,
                    )),
                    Err(err) => s.message = Err(err),
                })
                .build(k)
                .key("draft-export"),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_coalesces_wakes_but_keeps_latest_input_and_ignores_old_deadlines() {
        let mut state = State::default();
        let (sender, receiver) = mpsc::channel();
        state.drafts.worker = Some(sender);
        for ch in "Проверка".chars() {
            state.inputs.get_mut("term").unwrap().text.push(ch);
            state.changed("term");
        }
        let Job::Edit(first) = receiver.try_recv().unwrap() else {
            panic!("expected an autosave notification");
        };
        assert!(receiver.try_recv().is_err());
        assert_eq!(state.drafts.generation, 8);
        state.capture_draft(first);
        let Job::Write(snapshot, _, 8, false) = receiver.try_recv().unwrap() else {
            panic!("expected the latest draft");
        };
        assert_eq!(snapshot.form.buffers["term"], "Проверка");
        state.schedule_draft();
        assert!(matches!(receiver.try_recv(), Ok(Job::Edit(_))));
        state.reset_draft(None, false);
        assert!(matches!(receiver.try_recv(), Ok(Job::Switch(..))));
        state.schedule_draft();
        let Job::Edit(next) = receiver.try_recv().unwrap() else {
            panic!("expected a fresh deadline");
        };
        state.capture_draft(first);
        state.schedule_draft();
        assert!(receiver.try_recv().is_err());
        state.capture_draft(next);
        assert!(matches!(receiver.try_recv(), Ok(Job::Write(..))));
    }

    #[test]
    fn typing_after_discard_revokes_delayed_quit() {
        let mut state = State::default();
        let (sender, receiver) = std::sync::mpsc::channel();
        state.drafts.worker = Some(sender);
        state.reset_draft(None, true);
        let Job::Switch(None, Some(generation)) = receiver.recv().unwrap() else {
            panic!("expected a versioned quit request");
        };
        assert!(state.may_finish_quit(generation));
        state
            .inputs
            .insert("term".into(), rune::TextEdit::new("АСУ"));
        state.changed("term");
        assert!(!state.may_finish_quit(generation));
        assert!(matches!(receiver.recv().unwrap(), Job::Edit(_)));
    }

    #[test]
    fn concurrent_forms_fork_once_and_keep_editing_independently() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("recovery.db");
        let (base, _) = persist(&db, "WM-009", b"old", None).unwrap();
        let (first, forked) = persist(&db, "WM-009", b"table 1", Some(&base)).unwrap();
        assert!(!forked);
        let (second, forked) = persist(&db, "WM-009", b"table 2", Some(&base)).unwrap();
        assert!(forked);
        let (last, forked) = persist(&db, "WM-009", b"table 2b", Some(&second)).unwrap();
        assert!(!forked);
        assert_eq!(recovery::list(&db).unwrap().len(), 2);
        assert_eq!(recovery::load(&db, &first).unwrap(), b"table 1");
        assert_eq!(recovery::load(&db, &last).unwrap(), b"table 2b");
    }

    #[test]
    fn duplicate_resume_keeps_the_only_snapshot_and_its_version() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("recovery.db");
        let (base, _) = persist(&db, "WM-009", b"appendix", None).unwrap();
        let mut active = None;
        for _ in 0..2 {
            switch(&db, &mut active, Some(base.clone())).unwrap();
        }
        assert_eq!(recovery::load(&db, &base).unwrap(), b"appendix");
        let (_, forked) = persist(&db, "WM-009", b"edited appendix", active.as_ref()).unwrap();
        assert!(!forked);
        assert_eq!(recovery::list(&db).unwrap().len(), 1);
    }

    #[test]
    fn clearing_the_only_pending_row_removes_its_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("recovery.db");
        let (entry, _) = persist(&db, "WM-009", b"pending link", None).unwrap();
        let mut active = Some(entry);
        switch(&db, &mut active, None).unwrap();
        assert!(active.is_none());
        assert!(recovery::list(&db).unwrap().is_empty());
    }
}
