//! UI state holds widget history only. Workspace owns the document and all persistence.
pub(crate) mod about;
mod blocks;
mod dialogs;
mod drafts;
mod files;
mod form;
mod history;
mod jobs;
mod picker;
mod preferences;
mod preview;
mod references;
mod structure;
mod view;

use crate::{brand::Brand, workspace::Workspace};
use apple_kit::{self as ui, Kit, TreeModel};
use document_core::{Command, NodeId, RevisionInput};
use rune::{App, AppSpec, CloseResponse, QuitResponse, TextEdit, Tx, Waker};
use serde_json::json;
use std::collections::BTreeMap;

const TERM: [&str; 2] = ["term", "definition"];
const REVISION: [&str; 5] = ["date", "author", "reviewer", "description", "number"];
const CODE: &str = "meta.doc_id";
const PURPOSE: &str = "body.purpose";
const SCOPE: &str = "body.scope";
const TITLE: &str = "meta.title";
const TERMS: &str = "body.terms";
const LOG: &str = "body.change_log";

enum Action {
    Recover(Box<drafts::Resumed>),
    Open(crate::workspace::Saved),
    Import(picker::Import),
    Trash(crate::workspace::Saved),
    New(String, String),
    Remove(NodeId),
    RemoveSection(String),
    RemoveRevision(String),
    Quit,
}

struct State {
    startup: Option<Result<(), String>>,
    drafts: drafts::Drafts,
    workspace: Workspace,
    references: references::References,
    config: preferences::Preferences,
    light: Kit,
    dark: Kit,
    override_dark: Option<bool>,
    brand: Brand,
    tab: usize,
    tree: TreeModel<String>,
    tree_revision: u64,
    outline_focused: bool,
    active: String,
    section_moves: [bool; 4],
    automatic_code: bool,
    last_field: Option<String>,
    inputs: BTreeMap<String, TextEdit>,
    rejected: BTreeMap<String, String>,
    files: files::Files,
    preview: TextEdit,
    pages: preview::Pages,
    preview_revision: Option<u64>,
    message: Result<String, String>,
    pending: Option<Action>,
    after_save: Option<Action>,
    wake: Waker,
    job: Option<jobs::Job>,
    read: rune::Latest<Result<jobs::Read, String>>,
    release: Option<String>,
    word_draft: bool,
    dialog: Option<dialogs::Sheet>,
}

impl Default for State {
    fn default() -> Self {
        let mut s = Self {
            startup: None,
            drafts: drafts::Drafts::default(),
            workspace: Workspace::default(),
            references: references::References::default(),
            config: Default::default(),
            light: ui::theme(false),
            dark: ui::theme(true),
            override_dark: None,
            brand: Brand::default(),
            tab: 0,
            tree: TreeModel::new(),
            tree_revision: 0,
            outline_focused: false,
            active: PURPOSE.into(),
            section_moves: [false; 4],
            automatic_code: false,
            last_field: None,
            inputs: BTreeMap::new(),
            rejected: BTreeMap::new(),
            files: files::Files::default(),
            preview: TextEdit::default(),
            pages: preview::Pages::default(),
            preview_revision: None,
            message: Ok(String::new()),
            pending: None,
            after_save: None,
            wake: std::sync::Arc::new(|| {}),
            job: None,
            read: rune::Latest::default(),
            release: None,
            word_draft: false,
            dialog: None,
        };
        s.bind();
        s
    }
}

impl State {
    fn bind(&mut self) {
        self.read.cancel();
        self.files.menu = None;
        self.references.open = None;
        self.release = None;
        self.word_draft = false;
        self.dialog = None;
        self.inputs.clear();
        self.last_field = None;
        self.rejected.clear();
        self.active = PURPOSE.into();
        let doc = self.workspace.document();
        for field in document_core::catalog()
            .iter()
            .filter(|f| f.operations.contains(&"set"))
        {
            if let Some(serde_json::Value::String(value)) = doc.field(field.key) {
                self.inputs.insert(field.key.into(), TextEdit::new(value));
            }
        }
        self.automatic_code = false;
        self.inputs.insert(CODE.into(), TextEdit::new(doc.doc_id()));
        for key in TERM.into_iter().chain(REVISION) {
            self.inputs.insert(key.into(), TextEdit::default());
        }
        self.bind_blocks();
        self.bind_revision();
        self.fill_tree();
        self.tree.select(&self.active);
        self.tab = 0;
        self.preview = TextEdit::default();
        self.preview_revision = None;
        self.pages = preview::Pages::default();
    }

    // The tree is already virtualized. Allocate editable buffers only for
    // visited sections and keep those buffers until this document is closed.
    fn select_section(&mut self, id: &str) {
        self.active = id.into();
        if !id.starts_with('s') {
            return;
        }
        use document_core::Direction::*;
        self.section_moves =
            [Up, Down, Outdent, Indent].map(|d| self.workspace.document().can_move(id, d));
        let title = format!("{id}.title");
        if !self.inputs.contains_key(&title)
            && let Some(section) = self
                .workspace
                .document()
                .sections()
                .iter()
                .find(|s| s.id == id)
        {
            self.inputs.insert(title, TextEdit::new(&section.title));
            self.inputs
                .insert(format!("{id}.body"), TextEdit::new(&section.body));
        }
    }

    fn fill_tree(&mut self) {
        self.tree_revision += 1;
        self.tree.clear();
        for (id, label) in [
            (PURPOSE, "1. Цель"),
            (SCOPE, "2. Область применения"),
            (TERMS, "3. Термины"),
        ] {
            self.tree.insert(None, id, label.into());
        }
        for section in self.workspace.document().sections() {
            self.tree.insert(
                section.parent_id.as_deref(),
                &section.id,
                format!("{}. {}", section.number, section.title),
            );
        }
        self.block_tree();
        self.tree
            .insert(None, LOG, "Лист регистрации изменений".into());
        self.tree.expand_all();
    }

    fn set_tab(&mut self, tab: usize) {
        self.references.open = None;
        self.tab = tab;
        if tab == 2 {
            self.refresh_drafts();
        }
        self.message = Ok(String::new());
        self.files.menu = None;
        self.refresh_tab();
    }

    fn ready(&self) -> Result<(), String> {
        if let Some((field, err)) = self.rejected.first_key_value() {
            return Err(format!("{field} · {err}"));
        }
        for (fields, name) in [(&TERM[..], "термина"), (&REVISION[..], "ЛРИ")] {
            if fields.iter().any(|f| !self.inputs[*f].text.is_empty()) {
                return Err(format!("Добавьте строку {name} или очистите её поля."));
            }
        }
        if !self.inputs[blocks::LINK].text.is_empty() {
            return Err("Добавьте ссылку или очистите её поле.".into());
        }
        Ok(())
    }

    fn dirty(&self) -> bool {
        self.workspace.dirty() || self.ready().is_err()
    }

    fn changed(&mut self, key: &str) {
        if self.last_field.as_deref() != Some(key) {
            self.last_field = Some(key.into());
        }
        self.schedule_draft();
        self.message = Ok(String::new());
        if key == CODE {
            self.automatic_code = false;
            self.apply_code();
            return;
        }
        if TERM.contains(&key) || REVISION.contains(&key) || key == blocks::LINK {
            if REVISION.contains(&key) && self.dirty() {
                self.message =
                    Ok("Номер, дата и автор изменятся вместе после добавления строки ЛРИ.".into());
            }
            if !self.dirty() {
                self.reset_draft(None, false);
            }
            return;
        }
        if key.starts_with("last.") {
            return self.edit_revision(key);
        }
        // The text buffer stays owned by Rune. Borrow it for JSON patches so
        // serializing a section body doesn't first duplicate the whole string.
        let value = self.inputs[key].text.as_str();
        let address = blocks::address(key);
        let cmd = if let Some((node, part)) = address {
            Command::Edit {
                id: node.to_string(),
                value: if matches!(node, NodeId::Link(_)) {
                    value.into()
                } else {
                    json!({(part):value})
                },
            }
        } else if key.starts_with('s') {
            let (id, field) = key.rsplit_once('.').expect("section property");
            Command::Edit {
                id: id.into(),
                value: json!({(field):value}),
            }
        } else {
            Command::Set {
                field: key.into(),
                value: value.into(),
            }
        };
        match self.workspace.apply(cmd) {
            Ok(_) => {
                self.rejected.remove(key);
                if self.automatic_code
                    && matches!(
                        key,
                        "meta.department"
                            | "meta.division_code"
                            | "meta.discipline_code"
                            | "meta.index_code"
                            | "meta.language_code"
                    )
                {
                    self.regenerate();
                }
                if let Some((node, "title")) = address {
                    self.update_label(node);
                    self.tree_revision += 1;
                }
                if let Some(id) = key.strip_suffix(".title").filter(|id| id.starts_with('s')) {
                    let number = id.trim_start_matches('s');
                    if let Some(label) = self.tree.get_mut(id) {
                        *label = format!("{number}. {}", self.inputs[key].text);
                        self.tree_revision += 1;
                    }
                }
            }
            Err(err) => {
                self.rejected.insert(key.into(), err.clone());
                self.message = Err(err);
            }
        }
    }

    fn add_section(&mut self, nested: bool, tx: &mut Tx) {
        let parent = nested.then(|| self.active.clone());
        let title = if nested {
            "Новый подраздел"
        } else {
            "Новый раздел"
        };
        let cmd = Command::Add {
            field: "body.sections".into(),
            parent_id: parent,
            reference: None,
            value: json!({"title":title}),
        };
        match self.workspace.apply(cmd) {
            Ok(change) => {
                self.schedule_draft();
                let id = change.id.expect("added section");
                let heading = format!("{id}.title");
                self.inputs.insert(heading.clone(), TextEdit::new(title));
                self.inputs
                    .insert(format!("{id}.body"), TextEdit::default());
                // Recreate just the navigation labels to retain widget histories and rejected edits.
                self.fill_tree();
                self.tree.select(&id);
                self.tree.reveal(&id, tx);
                self.select_section(&id);
                self.message = Ok(String::new());
                let heading = format!("field-{heading}");
                tx.focus(heading.clone(), true);
                tx.select_all_text(heading);
            }
            Err(err) => self.message = Err(err),
        }
    }

    fn append(&mut self, log: bool) {
        let value = |k: &str| self.inputs[k].text.clone();
        if log && self.revision_invalid() {
            self.message = Err("Сначала исправьте поля последней редакции.".into());
            return;
        }
        let cmd = if log {
            let mut author = value("author");
            if author.trim().is_empty() {
                author = self.config.current.author.clone();
            }
            let input = RevisionInput {
                date: value("date"),
                author,
                reviewer: value("reviewer"),
                description: value("description"),
            };
            let revision = value("number");
            if revision.trim().is_empty() {
                Command::RevisionAppend { value: input }
            } else {
                Command::RevisionRegister {
                    revision,
                    value: input,
                }
            }
        } else {
            Command::Add {
                field: TERMS.into(),
                parent_id: None,
                reference: None,
                value: json!({"term":value("term"),"definition":value("definition")}),
            }
        };
        match self.workspace.apply(cmd) {
            Ok(_) => {
                self.schedule_draft();
                if log {
                    self.bind_revision();
                } else {
                    self.bind_blocks();
                }
                for key in if log { &REVISION[..] } else { &TERM[..] } {
                    self.inputs.insert((*key).into(), TextEdit::default());
                }
                self.message = Ok(if log {
                    "Редакция добавлена"
                } else {
                    "Термин добавлен"
                }
                .into());
            }
            Err(err) => self.message = Err(err),
        }
    }

    fn request(&mut self, action: Action, tx: &mut Tx) {
        if self.job.is_some() {
            self.message = Err("Дождитесь завершения операции.".into());
            return;
        }
        let trash = matches!(action, Action::Trash(_));
        self.pending = Some(action);
        if !trash && !self.dirty() {
            self.confirm(tx);
        }
    }

    fn confirm(&mut self, tx: &mut Tx) {
        match self.pending.take() {
            Some(Action::Open(row)) => self.open_file(row),
            Some(Action::Import(path)) => self.import_copy(path),
            Some(Action::Trash(row)) => self.trash(row),
            Some(Action::New(kind, id)) => self.new_file(kind, id),
            Some(Action::RemoveRevision(revision)) => self.delete_revision(revision, tx),
            Some(Action::RemoveSection(id)) => self.delete_section(id, tx),
            Some(Action::Remove(node)) => self.remove_block(node, tx),
            Some(Action::Quit) => self.discard_and_quit(tx),
            Some(Action::Recover(draft)) => self.recover_draft(*draft, tx),
            None => (),
        }
    }

    fn loaded(&mut self, tx: &mut Tx) {
        self.bind();
        self.reset_draft(None, false);
        self.drafts.source = None;
        if self.dirty() {
            self.schedule_draft();
        }
        self.message = Ok(String::new());
        tx.focus(format!("field-{TITLE}"), true);
    }

    fn validation_message(missing: Vec<String>) -> Result<String, String> {
        if missing.is_empty() {
            return Ok("Обязательные поля заполнены.".into());
        }
        let labels = missing.iter().map(|key| match key.as_str() {
            TITLE => "название",
            PURPOSE => "цель",
            SCOPE => "область применения",
            "body.sections" => "заголовок и текст раздела",
            "body.terms" => "термины и определения",
            "body.related_documents" => "связанные документы",
            "body.appendices" => "название приложения",
            "meta.approver" => "утверждающий",
            "meta.protocol" => "протокол",
            "body.change_log" | "meta.effective_date" | "meta.author" | "meta.revision" => {
                "лист регистрации изменений"
            }
            other => other,
        });
        let mut fields = Vec::new();
        for label in labels {
            if !fields.contains(&label) {
                fields.push(label);
            }
        }
        Err(format!("Проверьте поля — {}.", fields.join(", ")))
    }
}

#[cfg(any(feature = "tooling", test))]
fn scene(state: &mut State, tab: usize) {
    state.startup = None;
    // A capture is independent of the working directory.
    state.references = references::References::default();
    state.references.rows = storage::obsidian::defaults().expect("reference snapshot");
    let mut request: serde_json::Value =
        serde_json::from_str(include_str!("../../../../Migration/fixtures/release.json"))
            .expect("release fixture");
    let commands: Vec<Command> =
        serde_json::from_value(request["ops"].take()).expect("demo commands");
    for command in commands {
        state.workspace.apply(command).expect("demo edit");
    }
    if tab == 4 {
        let table = concat!(
            "| Канал | Сигнал | Единица |\n",
            "| --- | --- | --- |\n",
            "| AI-01 | Давление воды | МПа |\n",
            "| AI-02 | Температура | °C |",
        );
        let value = json!({
            "title": "Карта проверки",
            "body": "Контроль входных сигналов перед испытанием.",
            "tables": [{"title": "Аналоговые входы", "body": table}]
        });
        state
            .workspace
            .apply(Command::Add {
                field: blocks::APPS.into(),
                parent_id: None,
                reference: None,
                value,
            })
            .expect("appendix fixture");
    }
    state.bind();
    state.select_section(match tab {
        4 => "a1.t1",
        5 => LOG,
        _ => "s4.1",
    });
    state.tree.select(&state.active);
    if tab == 2 {
        let doc = state.workspace.document();
        state.files.replace(vec![crate::workspace::Saved {
            doc_type: doc.doc_type().into(),
            status: doc.meta("status").into(),
            department: doc.meta("department").into(),
            sha256: None,
            id: doc.doc_id().into(),
            title: doc.title().into(),
            path: format!("docs/{}.md", doc.doc_id()),
            revision: doc.revision().into(),
            date: doc.meta("effective_date").into(),
            updated: "2026-12-27 12:00:00".into(),
        }]);
        state.tab = tab;
    } else if tab == 3 {
        state.tab = tab;
        state.preview = TextEdit::new(state.workspace.preview().expect("scene preview"));
    } else {
        state.set_tab(if tab >= 4 { 0 } else { tab });
        match tab {
            6 => state.dialog = Some(dialogs::Sheet::About),
            8 => state.dialog = Some(dialogs::Sheet::File),
            9 => state.preferences(),
            10 => state.dialog = Some(dialogs::Sheet::Templates),
            7 => {
                state.release = Some("out/ST-001-r1/ST-001.docx".into());
                state.dialog = Some(dialogs::Sheet::Release);
            }
            _ => {}
        }
    }
    state.message = Ok("Демонстрационные данные · ST-001".into());
}

fn app() -> App<State> {
    drafts::attach(App::new(AppSpec {
        min_size: Some((900., 600.)),
        #[cfg(feature = "tooling")]
        scenes: &[
            ("editor", |s| scene(s, 0)),
            ("editor-list", |s| scene(s, 2)),
            ("editor-preview", |s| scene(s, 3)),
            ("editor-settings", |s| scene(s, 1)),
            ("editor-appendix", |s| scene(s, 4)),
            ("editor-log", |s| scene(s, 5)),
            ("editor-about", |s| scene(s, 6)),
            ("editor-release", |s| scene(s, 7)),
            ("editor-file", |s| scene(s, 8)),
            ("editor-preferences", |s| scene(s, 9)),
            ("editor-templates", |s| scene(s, 10)),
        ],
        setup: Some(|s: &mut State, wake| {
            if s.references.rows.is_empty() {
                s.config.loading.set_waker(wake.clone());
                if s.startup.is_none() {
                    s.reload_config();
                }
            }
            s.read.set_waker(wake.clone());
            s.wake = wake;
        }),
        poll: Some(|s, _, tx| s.poll_config() | s.references.poll() | s.poll(tx)),
        ..AppSpec::new(
            "Генератор документации",
            (1100., 720.),
            State::default,
            view::render,
        )
    }))
    .on_key_capture(dialogs::key)
    .on_quit_request(|s, tx| {
        if s.job.is_some() || s.dirty() {
            s.request(Action::Quit, tx);
            QuitResponse::Defer
        } else {
            QuitResponse::Quit
        }
    })
    .on_close_request(|s, tx| {
        if s.job.is_some() || s.dirty() {
            s.request(Action::Quit, tx);
            CloseResponse::Defer
        } else {
            CloseResponse::Close
        }
    })
}

fn select_workspace() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let root = if let Some(flag) = args
        .find(|flag| flag == "--workspace" || flag.to_string_lossy().starts_with("--workspace="))
    {
        let path = if flag == "--workspace" {
            args.next().map(std::path::PathBuf::from)
        } else {
            flag.to_str()
                .and_then(|s| s.strip_prefix("--workspace="))
                .map(std::path::PathBuf::from)
        };
        path.filter(|p| !p.as_os_str().is_empty())
            .ok_or("Укажите папку после --workspace.")?
    } else {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let home = exe.parent().ok_or("Не найден каталог программы.")?;
        if !home
            .join("pilot-version.json")
            .try_exists()
            .map_err(|e| e.to_string())?
        {
            return Ok(());
        }
        home.join("Workspace")
    };
    bootstrap::select(&root, true).map_err(|e| format!("{} · {e}", root.display()))
}

pub fn run() {
    if let Err(message) = select_workspace() {
        return AppSpec::new(
            "Рабочая папка",
            (680., 240.),
            String::new,
            |error: &String, _| {
                rune::col()
                    .padding(24.)
                    .child(rune::text(error.as_str()).wrap().role("alert"))
            },
        )
        .with_state(message)
        .run();
    }
    app()
        .with_state(State {
            startup: Some(Ok(())),
            ..State::default()
        })
        .run();
}

#[cfg(test)]
mod tests;
