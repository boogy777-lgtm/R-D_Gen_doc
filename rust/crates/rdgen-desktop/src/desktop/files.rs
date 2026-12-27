use super::{Action, State};
use crate::workspace::Saved;
use apple_kit::{self as ui, Button, Cell, Kit, SortDir, Table, TableColumn, TableState};
use rune::{El, TextEdit, Tx, row, text};
use std::borrow::Cow;

const COLUMNS: [&str; 5] = ["Код", "Название", "Редакция", "Введён", "Путь"];

fn cell<'a>(row: &'a Saved, column: &str) -> &'a str {
    match column {
        "Код" => &row.id,
        "Название" => &row.title,
        "Редакция" => &row.revision,
        "Введён" => &row.date,
        _ => &row.path,
    }
}

#[derive(Default)]
pub(super) struct Files {
    pub(super) code: TextEdit,
    search: TextEdit,
    table: TableState,
    list: Vec<Saved>,
    visible: Vec<usize>,
}

impl Files {
    pub(super) fn replace(&mut self, list: Vec<Saved>) {
        self.list = list;
        self.filter();
    }

    fn filter(&mut self) {
        let query = self.search.text.trim().to_lowercase();
        self.visible = self
            .list
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                [&r.id, &r.title]
                    .iter()
                    .any(|v| v.to_lowercase().contains(&query))
            })
            .map(|(i, _)| i)
            .collect();
        self.table.reset_selection();
        if let Some((key, dir)) = self.table.sort() {
            let column = key.to_owned();
            self.sort(&column, dir);
        }
    }

    fn sort(&mut self, key: &str, dir: SortDir) {
        let rows = &self.list;
        self.visible
            .sort_by(|&a, &b| dir.apply(cell(&rows[a], key).cmp(cell(&rows[b], key))));
    }

    fn row(&self, i: usize) -> &Saved {
        &self.list[self.visible[i]]
    }
}

pub(super) fn render(s: &State, k: &Kit) -> El {
    let files = &s.files;
    let search = ui::search_field(k, &files.search, "Код или название")
        .on_edit(|s: &mut State| &mut s.files.search)
        .on_change(|s: &mut State, _| s.files.filter())
        .build(k)
        .key("find")
        .flex_basis(0.)
        .min_w(0.)
        .grow(1.);
    let mut table = Table::new(
        |s: &State| &s.files.table,
        |s: &mut State| &mut s.files.table,
        |s: &State| s.files.visible.len(),
        |s: &State, i| Cow::Borrowed(&s.files.row(i).path),
    )
    .key("saved")
    .name("Документы в docs");
    for (i, key) in COLUMNS.into_iter().enumerate() {
        let column = TableColumn::new(key, key).sortable();
        table = table.column(if matches!(i, 1 | 4) {
            column.flex(if i == 1 { 2. } else { 1. }).min(116.)
        } else {
            column.width([126., 0., 114., 124., 0.][i]).min(90.)
        });
    }
    let table = table
        .cell(|s, i, key| Cell::text(cell(s.files.row(i), key)))
        .on_sort(|s, key, dir, _| s.files.sort(key, dir))
        .on_open(|s, path, tx| s.request(Action::Open(path.into()), tx))
        .scroll_bar(true)
        .zebra(true)
        .build(s, k)
        .grow(1.)
        .min_h(0.);
    let selected = files.table.selected().next();
    let disabled = s.job.is_some() || selected.is_none();
    let open = selected.map(str::to_owned);
    let export = open.clone();
    ui::panel(k)
        .child(
            row()
                .gap(10.)
                .center_y()
                .w_full()
                .child(search)
                .child(
                    Button::new("Обновить")
                        .on_press(|s: &mut State| s.set_tab(2))
                        .build(k)
                        .key("refresh"),
                )
                .child(
                    Button::new("Открыть")
                        .disabled(disabled)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            if let Some(path) = &open {
                                s.request(Action::Open(path.clone()), tx);
                            }
                        })
                        .build(k)
                        .key("open"),
                )
                .child(
                    Button::new("Word с диска")
                        .disabled(disabled)
                        .on_press(move |s: &mut State| {
                            if let Some(path) = &export {
                                s.export(Some(path.clone()));
                            }
                        })
                        .build(k)
                        .key("export-saved"),
                ),
        )
        .child(table)
        .child(super::drafts::controls(s, k))
        .child(
            row()
                .gap(12.)
                .center_y()
                .w_full()
                .child(
                    text(format!("Документов в docs · {}", files.visible.len()))
                        .font(k.ty.text_small)
                        .color(k.c.text_muted)
                        .grow(1.),
                )
                .child(
                    ui::text_field(&files.code, "Код нового документа")
                        .placeholder("Например, ST-002")
                        .on_edit(|s: &mut State| &mut s.files.code)
                        .build(k)
                        .key("new-id")
                        .w(235.),
                )
                .child(
                    Button::new("Создать ST")
                        .disabled(s.job.is_some() || files.code.text.trim().is_empty())
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            s.request(Action::New(s.files.code.text.trim().into()), tx)
                        })
                        .build(k)
                        .key("new"),
                ),
        )
}
