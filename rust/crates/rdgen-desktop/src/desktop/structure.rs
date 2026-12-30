//! Re-key existing Rune controls using the numbering decided by Document::apply.
//! Rebinding text would silently reset selection, undo and uncommitted input.
use super::{Action, State, TERMS};
use apple_kit::{Button, ButtonVariant, Kit};
use document_core::{ChangeSet, Command, Direction, NodeId};
use rune::{El, Tx, row};
use std::collections::BTreeMap;

fn remap(key: String, change: &ChangeSet) -> Option<String> {
    if let Some((id, property)) = key.rsplit_once('.')
        && (id.starts_with('s') || id.parse::<NodeId>().is_ok())
    {
        let next = change.after(id)?;
        if next != id {
            return Some(format!("{next}.{property}"));
        }
    }
    Some(key)
}

fn shift<V>(map: &mut BTreeMap<String, V>, change: &ChangeSet) {
    *map = std::mem::take(map)
        .into_iter()
        .filter_map(|(key, value)| Some((remap(key, change)?, value)))
        .collect();
}

impl State {
    pub(super) fn restructure(&mut self, command: Command, fallback: Option<String>, tx: &mut Tx) {
        let change = match self.workspace.apply(command) {
            Ok(change) => change,
            Err(error) => {
                self.message = Err(error);
                return;
            }
        };
        shift(&mut self.inputs, &change);
        shift(&mut self.rejected, &change);
        self.last_field = self.last_field.take().and_then(|key| remap(key, &change));
        let active = change
            .after(fallback.as_deref().unwrap_or(&self.active))
            .unwrap_or_else(|| TERMS.into());
        self.focus_block(active, tx);
        if let Some(key) = &self.last_field
            && let Some((id, _)) = key.rsplit_once('.')
            && (id == self.active || matches!(id.parse(), Ok(NodeId::Link(_) | NodeId::Term(_))))
        {
            tx.focus(format!("field-{key}"), true);
        } else {
            tx.focus("tree", tx.focus_visible());
        }
    }

    pub(super) fn delete_section(&mut self, id: String, tx: &mut Tx) {
        // Prefer the parent. When removing a root, use a surviving sibling.
        let fallback = self.tree.parent(&id).map(str::to_owned).or_else(|| {
            self.tree
                .children(None)
                .find(|n| n.starts_with('s') && *n != id)
                .map(str::to_owned)
        });
        let fallback = fallback.unwrap_or_else(|| TERMS.to_owned());
        self.restructure(Command::Remove { id }, Some(fallback), tx);
    }
}

pub(super) fn moves(s: &State, k: &Kit, id: &str, section: bool) -> El {
    use Direction::*;
    let mut group = row().gap(4.).role("group").label("Перемещение");
    for (i, (direction, key, glyph, hint)) in [
        (Up, "up", "↑", "Переместить выше"),
        (Down, "down", "↓", "Переместить ниже"),
        (Outdent, "outdent", "←", "На уровень выше"),
        (Indent, "indent", "→", "Вложить в предыдущий раздел"),
    ]
    .into_iter()
    .enumerate()
    {
        if !section && matches!(direction, Indent | Outdent) {
            continue;
        }
        let enabled = if section {
            s.section_moves[i]
        } else {
            s.workspace.document().can_move(id, direction)
        };
        let target = id.to_owned();
        group = group.child(
            Button::new(glyph)
                .help(hint)
                .press_on_return(true)
                .disabled(!enabled)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.restructure(
                        Command::Move {
                            id: target.clone(),
                            direction,
                        },
                        None,
                        tx,
                    )
                })
                .build(k)
                .label(hint)
                .key(format!("{key}-{id}")),
        );
    }
    group
}

pub(super) fn remove_section(k: &Kit) -> El {
    Button::new("Удалить")
        .variant(ButtonVariant::Danger)
        .help("Удалить раздел вместе с его подразделами")
        .on_press(|s: &mut State| s.pending = Some(Action::RemoveSection(s.active.clone())))
        .build(k)
        .key("remove-section")
}
