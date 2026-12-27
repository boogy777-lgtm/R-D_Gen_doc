//! Only the latest revision has controls. A new revision always has its own buffers.
use super::{
    Action, State,
    form::{input, pair},
};
use apple_kit::{Button, ButtonVariant, Kit};
use document_core::{Command, RevisionEdit};
use rune::{El, TextEdit, Tx, col, row, text};

const AUTHOR: &str = "last.author";
const REVIEWER: &str = "last.reviewer";
const DESCRIPTION: &str = "last.description";

impl State {
    pub(super) fn bind_revision(&mut self) {
        for key in [AUTHOR, REVIEWER, DESCRIPTION] {
            self.inputs.remove(key);
            self.rejected.remove(key);
        }
        if let Some(entry) = self.workspace.document().change_log().last() {
            for (key, value) in [
                (AUTHOR, &entry.author),
                (REVIEWER, &entry.reviewer),
                (DESCRIPTION, &entry.description),
            ] {
                self.inputs.insert(key.into(), TextEdit::new(value));
            }
        }
    }

    pub(super) fn revision_invalid(&self) -> bool {
        [AUTHOR, REVIEWER, DESCRIPTION]
            .iter()
            .any(|key| self.rejected.contains_key(*key))
    }

    pub(super) fn edit_revision(&mut self, field: &str) {
        let Some(last) = self.workspace.document().change_log().last() else {
            return;
        };
        let value = |key| (key == field).then(|| self.inputs[field].text.clone());
        let command = Command::RevisionEdit {
            revision: last.revision.clone(),
            value: RevisionEdit {
                author: value(AUTHOR),
                reviewer: value(REVIEWER),
                description: value(DESCRIPTION),
            },
        };
        match self.workspace.apply(command) {
            Ok(_) => {
                self.rejected.remove(field);
            }
            Err(error) => {
                self.rejected.insert(field.into(), error.clone());
                self.message = Err(error);
            }
        }
    }

    pub(super) fn delete_revision(&mut self, revision: String, tx: &mut Tx) {
        match self.workspace.apply(Command::RevisionRemove { revision }) {
            Ok(_) => {
                self.bind_revision();
                self.schedule_draft();
                self.message = Ok("Последняя редакция удалена".into());
                tx.focus("field-date", true);
            }
            Err(err) => self.message = Err(err),
        }
    }
}

pub(super) fn revisions(s: &State, k: &Kit) -> El {
    let mut list = col().w_full().gap(12.);
    let Some((last, history)) = s.workspace.document().change_log().split_last() else {
        return list;
    };
    let revision = last.revision.clone();
    list = list
        .child(
            row()
                .center_y()
                .w_full()
                .gap(8.)
                .child(
                    text(format!("Ред. {}   ·   {}", last.revision, last.date))
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .grow(1.)
                        .min_w(0.)
                        .truncate_fade(),
                )
                .child(
                    Button::new("Удалить редакцию")
                        .variant(ButtonVariant::Danger)
                        .on_press(move |s: &mut State| {
                            s.pending = Some(Action::RemoveRevision(revision.clone()))
                        })
                        .build(k)
                        .key("delete-revision"),
                ),
        )
        .child(pair(
            input(s, k, AUTHOR, "Автор редакции", 1),
            input(s, k, REVIEWER, "Проверил редакцию", 1),
        ))
        .child(input(s, k, DESCRIPTION, "Что изменилось", 1));
    if !history.is_empty() {
        list = list.child(
            text("История · только чтение")
                .font(k.ty.ui_medium)
                .color(k.c.text_muted),
        );
    }
    for entry in history.iter().rev() {
        list = list.child(
            text(format!(
                "Ред. {}   ·   {}   ·   {}   ·   {}\n{}",
                entry.revision, entry.date, entry.author, entry.reviewer, entry.description
            ))
            .font(k.ty.text_small)
            .color(k.c.text_muted)
            .wrap()
            .w_full(),
        );
    }
    list
}
