//! Map collection rows to Rune controls. All edits, validation, numbering and
//! address changes go through the same domain API as the CLI.
use super::structure::moves;
use super::{
    Action, State, TERMS,
    form::{input, pair},
};
use apple_kit::{Button, ButtonVariant, Kit};
use document_core::{Command, NodeId, NodeId::*};
use rune::{El, TextEdit, Tx, col, row, text};
use serde_json::json;

pub(super) const LINK: &str = "new-link";
pub(super) const APPS: &str = "body.appendices";
const LINKS: &str = "body.related_documents";
const TRAINING: &str = "training";

pub(super) fn handles(id: &str) -> bool {
    matches!(id, APPS | LINKS | TRAINING) || matches!(id.parse(), Ok(Appendix(_) | Table(..)))
}

pub(super) fn address(key: &str) -> Option<(NodeId, &str)> {
    let (id, part) = key.rsplit_once('.')?;
    Some((id.parse().ok()?, part))
}

impl State {
    // Bind only missing fields. Adding one row must preserve pending input, IME
    // and undo history in every previously mounted field.
    pub(super) fn bind_blocks(&mut self) {
        let data = self.workspace.document().snapshot();
        let inputs = &mut self.inputs;
        inputs.entry(LINK.into()).or_default();
        let mut bind = |node: NodeId, name: &str, text: &str| {
            inputs
                .entry(format!("{node}.{name}"))
                .or_insert_with(|| TextEdit::new(text));
        };
        for (i, t) in data.terms.iter().enumerate() {
            bind(Term(i), "term", &t.term);
            bind(Term(i), "definition", &t.definition);
        }
        for (i, link) in data.related_documents.iter().enumerate() {
            bind(Link(i), "value", link);
        }
        for (i, a) in data.appendices.iter().enumerate() {
            bind(Appendix(i), "title", &a.title);
            bind(Appendix(i), "body", &a.body);
            for (j, t) in a.tables.iter().enumerate() {
                bind(Table(i, j), "title", &t.title);
                bind(Table(i, j), "body", &t.body);
            }
        }
    }

    fn label_for(&self, node: NodeId) -> String {
        let doc = self.workspace.document();
        let data = doc.snapshot();
        match node {
            Appendix(i) => format!("{}. {}", i + 1, data.appendices[i].title),
            Table(i, j) => format!(
                "Таблица {}. {}",
                doc.table_number(i, j).expect("bound table"),
                data.appendices[i].tables[j].title
            ),
            _ => unreachable!("only appendix nodes are mounted in the tree"),
        }
    }

    pub(super) fn update_label(&mut self, node: NodeId) {
        let name = self.label_for(node);
        if let Some(label) = self.tree.get_mut(&node.to_string()) {
            *label = name;
        }
    }

    pub(super) fn block_tree(&mut self) {
        self.tree.insert(None, TRAINING, "Обучение".into());
        self.tree.insert(None, LINKS, "Связанные документы".into());
        self.tree.insert(None, APPS, "Приложения".into());
        for (i, a) in self
            .workspace
            .document()
            .snapshot()
            .appendices
            .iter()
            .enumerate()
        {
            let id = Appendix(i).to_string();
            self.tree
                .insert(Some(APPS), &id, self.label_for(Appendix(i)));
            for j in 0..a.tables.len() {
                let table = Table(i, j);
                self.tree
                    .insert(Some(&id), table.to_string(), self.label_for(table));
            }
        }
    }

    pub(super) fn focus_block(&mut self, id: String, tx: &mut Tx) {
        self.fill_tree();
        self.select_section(&id);
        self.tree.select(&self.active);
        self.tree.reveal(&self.active, tx);
        self.schedule_draft();
        self.message = Ok(String::new());
    }

    fn add_block(&mut self, field: &str, parent: Option<String>, tx: &mut Tx) {
        let value = match field {
            LINKS => json!(self.inputs[LINK].text),
            APPS => json!({"title":"Новое приложение","tables":[{"title":""}]}),
            _ => json!({"title":"Новая таблица"}),
        };
        let result = self.workspace.apply(Command::Add {
            field: field.into(),
            parent_id: parent,
            reference: None,
            value,
        });
        match result {
            Err(err) => self.message = Err(err),
            Ok(change) => {
                let id = change.id.expect("added row");
                self.bind_blocks();
                if field == LINKS {
                    self.inputs.insert(LINK.into(), TextEdit::default());
                    self.focus_block(LINKS.into(), tx);
                    tx.focus(format!("field-{LINK}"), true);
                } else {
                    let key = format!("field-{id}.title");
                    self.focus_block(id, tx);
                    tx.focus(key.clone(), true);
                    tx.select_all_text(key);
                }
            }
        }
    }

    pub(super) fn remove_block(&mut self, node: NodeId, tx: &mut Tx) {
        let next = match node {
            Appendix(_) => APPS.into(),
            Table(a, _) => Appendix(a).to_string(),
            Link(_) => LINKS.into(),
            Term(_) => TERMS.into(),
        };
        self.restructure(
            Command::Remove {
                id: node.to_string(),
            },
            Some(next),
            tx,
        );
    }
}

fn delete(k: &Kit, node: NodeId) -> El {
    Button::new("Удалить")
        .variant(ButtonVariant::Danger)
        .on_press(move |s: &mut State| s.pending = Some(Action::Remove(node)))
        .build(k)
        .key(format!("remove-{node}"))
}

pub(super) fn terms(s: &State, k: &Kit) -> El {
    let mut list = col().w_full().gap(12.);
    for i in 0..s.workspace.document().terms().len() {
        let id = Term(i);
        list = list.child(
            row()
                .w_full()
                .gap(8.)
                .items_end()
                .child(
                    pair(
                        input(s, k, &format!("{id}.term"), "Термин", 1),
                        input(s, k, &format!("{id}.definition"), "Определение", 1),
                    )
                    .grow(1.)
                    .min_w(0.)
                    .flex_basis(0.),
                )
                .child(moves(s, k, &id.to_string(), false))
                .child(delete(k, id)),
        );
    }
    list
}

fn links(s: &State, k: &Kit) -> El {
    let mut list = col()
        .w_full()
        .gap(12.)
        .child(input(
            s,
            k,
            "body.parent_document",
            "Родительский документ",
            1,
        ))
        .child(
            row()
                .w_full()
                .gap(8.)
                .items_end()
                .child(
                    input(s, k, LINK, "Код связанного документа", 1)
                        .grow(1.)
                        .min_w(0.)
                        .flex_basis(0.),
                )
                .child(
                    Button::new("Добавить")
                        .on_press(|s: &mut State, tx: &mut Tx| s.add_block(LINKS, None, tx))
                        .build(k)
                        .key("add-link"),
                ),
        );
    for i in 0..s.workspace.document().snapshot().related_documents.len() {
        let id = Link(i);
        list = list.child(
            row()
                .w_full()
                .gap(8.)
                .items_end()
                .child(
                    input(s, k, &format!("{id}.value"), "Связанный документ", 1)
                        .grow(1.)
                        .min_w(0.)
                        .flex_basis(0.),
                )
                .child(moves(s, k, &id.to_string(), false))
                .child(delete(k, id)),
        );
    }
    list
}

pub(super) fn view(s: &State, k: &Kit) -> El {
    let base = col().gap(12.).w_full();
    match s.active.as_str() {
        TRAINING => base
            .child(input(
                s,
                k,
                "body.primary_training",
                "Первичное обучение",
                3,
            ))
            .child(input(
                s,
                k,
                "body.recurrent_training",
                "Повторное обучение",
                3,
            )),
        LINKS => links(s, k),
        APPS => {
            let hint = concat!(
                "Каждое приложение начинается с новой страницы. ",
                "Нумерация таблиц общая для всех приложений."
            );
            base.child(
                text("Приложения")
                    .color(k.c.text_accent)
                    .font(k.ty.body_medium),
            )
            .child(
                text(hint)
                    .color(k.c.text_muted)
                    .font(k.ty.text_small)
                    .wrap()
                    .w_full(),
            )
            .child(
                Button::new("Добавить приложение")
                    .on_press(|s: &mut State, tx: &mut Tx| s.add_block(APPS, None, tx))
                    .build(k)
                    .key("add-appendix"),
            )
        }
        id => {
            let node = id.parse::<NodeId>().expect("mounted row");
            let mut actions = row().gap(10.).center_y().w_full();
            let label = match node {
                Appendix(i) => {
                    let add = Button::new("Добавить таблицу")
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.add_block("body.appendices.tables", Some(Appendix(i).to_string()), tx)
                        })
                        .build(k)
                        .key("add-table");
                    actions = actions.child(add);
                    format!("Приложение {}", i + 1)
                }
                Table(a, t) => {
                    let number = s.workspace.document().table_number(a, t).expect("table");
                    format!("Таблица {number} · приложение {}", a + 1)
                }
                _ => unreachable!(),
            };
            base.key("appendix-card")
                .fill(k.c.hover)
                .radius(k.radius.md)
                .border(
                    1.,
                    if k.dark {
                        k.c.border_active
                    } else {
                        rune::Color::srgb(0xFFB59A)
                    },
                )
                .padding(if matches!(node, Table(..)) { 8. } else { 10. })
                .child(
                    actions
                        .child(rune::el().grow(1.))
                        .child(moves(s, k, id, false))
                        .child(delete(k, node)),
                )
                .child(input(s, k, &format!("{id}.title"), &label, 1))
                .child(input(
                    s,
                    k,
                    &format!("{id}.body"),
                    "Содержание в Markdown",
                    7,
                ))
        }
    }
}
