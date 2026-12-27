//! UI state holds widget history only. Workspace owns the document and all persistence.
mod blocks;
mod drafts;
mod files;
mod form;
mod history;
mod references;
mod structure;
mod view;

use crate::{brand::Brand, workspace::Workspace};
use apple_kit::{self as ui, Kit, TreeModel};
use document_core::{Command, NodeId, RevisionInput};
use rune::{App, AppSpec, CloseResponse, QuitResponse, TextEdit, Tx, Waker};
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::mpsc::{self, Receiver, TryRecvError},
};

const TERM: [&str; 2] = ["term", "definition"];
const REVISION: [&str; 4] = ["date", "author", "reviewer", "description"];
const PURPOSE: &str = "body.purpose";
const SCOPE: &str = "body.scope";
const TITLE: &str = "meta.title";
const TERMS: &str = "body.terms";
const LOG: &str = "body.change_log";

type ExportResult = Result<(String, bool), String>;

enum Action {
    Recover(Box<drafts::Resumed>),
    Open(String),
    New(String, String),
    Remove(NodeId),
    RemoveSection(String),
    RemoveRevision(String),
    Quit,
}

struct State {
    drafts: drafts::Drafts,
    workspace: Workspace,
    references: references::References,
    light: Kit,
    dark: Kit,
    override_dark: Option<bool>,
    brand: Brand,
    tab: usize,
    tree: TreeModel<String>,
    active: String,
    last_field: Option<String>,
    inputs: BTreeMap<String, TextEdit>,
    rejected: BTreeMap<String, String>,
    files: files::Files,
    preview: TextEdit,
    message: Result<String, String>,
    pending: Option<Action>,
    wake: Waker,
    job: Option<Receiver<ExportResult>>,
}

impl Default for State {
    fn default() -> Self {
        let mut s = Self {
            drafts: drafts::Drafts::default(),
            workspace: Workspace::default(),
            references: references::References::default(),
            light: ui::theme(false),
            dark: ui::theme(true),
            override_dark: None,
            brand: Brand::default(),
            tab: 0,
            tree: TreeModel::new(),
            active: PURPOSE.into(),
            last_field: None,
            inputs: BTreeMap::new(),
            rejected: BTreeMap::new(),
            files: files::Files::default(),
            preview: TextEdit::default(),
            message: Ok(String::new()),
            pending: None,
            wake: std::sync::Arc::new(|| {}),
            job: None,
        };
        s.bind();
        s
    }
}

impl State {
    fn bind(&mut self) {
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
        for key in TERM.into_iter().chain(REVISION) {
            self.inputs.insert(key.into(), TextEdit::default());
        }
        for section in doc.sections() {
            self.inputs.insert(
                format!("{}.title", section.id),
                TextEdit::new(&section.title),
            );
            self.inputs
                .insert(format!("{}.body", section.id), TextEdit::new(&section.body));
        }
        self.bind_blocks();
        self.bind_revision();
        self.fill_tree();
        self.tree.select(&self.active);
        self.tab = 0;
        self.preview = TextEdit::default();
    }

    fn fill_tree(&mut self) {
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
        match tab {
            2 => match self.workspace.list() {
                Ok(list) => self.files.replace(list),
                Err(err) => {
                    self.files.replace(Vec::new());
                    self.message = Err(err);
                }
            },
            3 => {
                self.preview = TextEdit::default();
                match self.ready().and_then(|_| self.workspace.preview()) {
                    Ok(markdown) => self.preview = TextEdit::new(markdown),
                    Err(err) => self.message = Err(err),
                }
            }
            _ => {}
        }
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
        if TERM.contains(&key) || REVISION.contains(&key) || key == blocks::LINK {
            if !self.dirty() {
                self.reset_draft(None, false);
            }
            return;
        }
        if key.starts_with("last.") {
            return self.edit_revision(key);
        }
        let value = self.inputs[key].text.clone();
        let cmd = if let Some((node, part)) = blocks::address(key) {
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
                if let Some((node, "title")) = blocks::address(key) {
                    self.update_label(node);
                }
                if let Some(id) = key.strip_suffix(".title").filter(|id| id.starts_with('s')) {
                    let number = id.trim_start_matches('s');
                    if let Some(label) = self.tree.get_mut(id) {
                        *label = format!("{number}. {}", self.inputs[key].text);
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
                self.active = id;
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
            Command::RevisionAppend {
                value: RevisionInput {
                    date: value("date"),
                    author: value("author"),
                    reviewer: value("reviewer"),
                    description: value("description"),
                },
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
            self.message = Err("Дождитесь завершения экспорта.".into());
            return;
        }
        self.pending = Some(action);
        if !self.dirty() {
            self.confirm(tx);
        }
    }

    fn confirm(&mut self, tx: &mut Tx) {
        let result = match self.pending.take() {
            Some(Action::Open(path)) => self.workspace.open(&path),
            Some(Action::New(kind, id)) => self.workspace.create_typed(&kind, &id),
            Some(Action::RemoveRevision(revision)) => return self.delete_revision(revision, tx),
            Some(Action::RemoveSection(id)) => return self.delete_section(id, tx),
            Some(Action::Remove(node)) => return self.remove_block(node, tx),
            Some(Action::Quit) => return self.discard_and_quit(tx),
            Some(Action::Recover(draft)) => return self.recover_draft(*draft, tx),
            None => return,
        };
        match result {
            Ok(()) => {
                self.bind();
                self.reset_draft(None, false);
                self.drafts.source = None;
                if self.dirty() {
                    self.schedule_draft();
                }
                self.files.code = TextEdit::default();
                self.message = Ok(String::new());
                tx.focus(format!("field-{TITLE}"), true);
            }
            Err(err) => self.message = Err(err),
        }
    }

    fn validate(&mut self) {
        self.message = self.ready().and_then(|()| {
            let missing = self.workspace.validate();
            if missing.is_empty() {
                return Ok("Обязательные поля заполнены.".into());
            }
            let labels = missing.iter().map(|key| match key.as_str() {
                TITLE => "название",
                PURPOSE => "цель",
                SCOPE => "область применения",
                "body.sections" => "текст раздела",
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
        });
    }

    fn save(&mut self) {
        if self.job.is_none() {
            self.message = self
                .ready()
                .and_then(|()| self.workspace.save())
                .map(|p| format!("Сохранено · {p}"));
            if self.message.is_ok() {
                self.reset_draft(None, false);
            }
        }
    }

    // One writer per window. Edits continue against the live model during export.
    fn export(&mut self, source: Option<String>) {
        if self.job.is_some() {
            return;
        }
        if source.is_none()
            && let Err(err) = self.ready()
        {
            self.message = Err(err);
            return;
        }
        let snapshot = self.workspace.clone();
        let wake = self.wake.clone();
        let (sender, receiver) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("rdgen-word".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(|| match source {
                    Some(path) => snapshot.export_saved(&path),
                    None => snapshot.export_form(),
                })
                .unwrap_or_else(|_| Err("Сбой экспорта. Проверьте каталог выпуска.".into()));
                let _ = sender.send(result);
                wake();
            });
        match worker {
            Ok(_) => {
                self.job = Some(receiver);
                self.message = Ok(String::new());
            }
            Err(err) => self.message = Err(err.to_string()),
        }
    }

    fn poll(&mut self) -> bool {
        let Some(receiver) = &self.job else {
            return false;
        };
        self.message = match receiver.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("Потеряна связь с потоком экспорта.".into()),
            Ok(result) => result.map(|(path, synthetic)| {
                let profile = if synthetic {
                    "Встроенный профиль"
                } else {
                    "Шаблон из docs"
                };
                format!("{profile} · {path}")
            }),
        };
        self.job = None;
        true
    }
}

#[cfg(feature = "tooling")]
fn scene(state: &mut State, tab: usize) {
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
    state.active = if tab == 4 { "a1.t1" } else { "s4.1" }.into();
    state.tree.select(&state.active);
    if tab == 2 {
        let doc = state.workspace.document();
        state.files.replace(vec![crate::workspace::Saved {
            id: doc.doc_id().into(),
            title: doc.title().into(),
            path: format!("docs/{}.md", doc.doc_id()),
            revision: doc.revision().into(),
            date: doc.meta("effective_date").into(),
        }]);
        state.tab = tab;
    } else {
        state.set_tab(if tab == 4 { 0 } else { tab });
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
        ],
        setup: Some(|s: &mut State, wake| {
            if s.references.rows.is_empty() {
                s.references.start(wake.clone());
            }
            s.wake = wake;
        }),
        poll: Some(|s, _, _| s.references.poll() | s.poll()),
        ..AppSpec::new(
            "Генератор документации",
            (1100., 720.),
            State::default,
            view::render,
        )
    }))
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

pub fn run() {
    app().run();
}

#[cfg(test)]
mod tests;
