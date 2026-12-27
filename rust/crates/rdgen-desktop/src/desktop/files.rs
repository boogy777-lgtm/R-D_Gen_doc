use super::{Action, State};
use crate::workspace::Saved;
use apple_kit::{self as ui, Button, Cell, Kit, SortDir, Table, TableColumn, TableState};
use rune::{El, PointerPress, TextEdit, Tx, row, text};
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
    pub(super) menu: Option<PointerPress>,
    kind: Option<String>,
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
        self.menu = None;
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

impl State {
    fn propose(&mut self, tx: &mut Tx) {
        let doc = self.workspace.document();
        let kind = self.files.kind.as_deref().unwrap_or("ST");
        let name = doc.meta("department");
        let department = self.references.rows.get("departments").and_then(|rows| {
            rows.iter()
                .find(|r| r.label == name || r.code == name)
                .map(|r| r.parent.as_deref().unwrap_or(&r.code))
        });
        let mut taken = std::collections::BTreeSet::new();
        taken.insert(doc.doc_id().to_uppercase());
        for row in &self.files.list {
            taken.insert(row.id.to_uppercase());
            if let Some(stem) = std::path::Path::new(&row.path).file_stem() {
                taken.insert(stem.to_string_lossy().to_uppercase());
            }
        }
        let suggestion = (1..)
            .map(|seq| doc.proposed_id(kind, department, seq))
            .find(|id| !taken.contains(&id.to_uppercase()))
            .expect("one free code");
        self.files.code = TextEdit::new(suggestion);
        tx.focus("new-id", true);
        tx.select_all_text("new-id");
        self.message =
            Ok("Предложен код по реквизитам формы. Перед созданием его можно изменить.".into());
    }

    fn selected_file(&self) -> Option<&Saved> {
        let path = self.files.table.selected().next()?;
        self.files.list.iter().find(|row| row.path == path)
    }

    fn may_trash(&self) -> bool {
        self.job.is_none()
            && self
                .selected_file()
                .is_some_and(|row| row.sha256.is_some() && self.workspace.path() != Some(&row.path))
    }

    fn open_selected(&mut self, tx: &mut Tx) {
        self.files.menu = None;
        if let Some(row) = self.selected_file() {
            self.request(Action::Open(row.clone()), tx);
        }
    }

    fn export_selected(&mut self) {
        self.files.menu = None;
        if let Some(row) = self.selected_file() {
            self.export(Some(row.clone()));
        }
    }

    pub(super) fn trash_selected(&mut self, tx: &mut Tx) {
        self.files.menu = None;
        if self.may_trash()
            && let Some(row) = self.selected_file()
        {
            self.request(Action::Trash(row.clone()), tx);
        }
    }
}

pub(super) fn render(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    let files = &s.files;
    let kind = files.kind.as_deref().unwrap_or("ST");
    let types = ui::Select::options(
        "kind",
        document_core::TYPES.iter().map(|&code| {
            let name = s
                .references
                .rows
                .get("types")
                .and_then(|rows| rows.iter().find(|r| r.code == code));
            let opt = ui::SelectOption::new(code, code);
            if let Some(row) = name {
                opt.detail(&row.label)
            } else {
                opt
            }
        }),
    )
    .label("Тип документа")
    .width(94.)
    .menu_width(336.)
    .current(Some(kind))
    .open(s.references.open == Some("kind"))
    .on_toggle(|s: &mut State| {
        s.references.open = (s.references.open != Some("kind")).then_some("kind")
    })
    .on_close(|s: &mut State| s.references.open = None)
    .on_choose(|s: &mut State, id: &str, _: &mut Tx| {
        s.files.kind = Some(id.into());
        s.references.open = None;
    })
    .build(k, layer);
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
        .row(|s, i, row| {
            let path = s.files.row(i).path.clone();
            row.on_secondary_press(move |s: &mut State, p, _| {
                s.files.table.select(&path);
                s.files.menu = Some(p);
            })
        })
        .on_sort(|s, key, dir, _| s.files.sort(key, dir))
        .on_open(|s, path, tx| {
            if let Some(row) = s.files.list.iter().find(|r| r.path == path) {
                s.request(Action::Open(row.clone()), tx);
            }
        })
        .scroll_bar(true)
        .zebra(true)
        .build(s, k)
        .grow(1.)
        .min_h(0.);
    let selected = files.table.selected().next();
    let disabled = s.job.is_some() || selected.is_none();
    let panel = ui::panel(k)
        .w_full()
        .h_full()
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
                        .on_press(State::open_selected)
                        .build(k)
                        .key("open"),
                )
                .child(
                    Button::new("Word с диска")
                        .disabled(disabled)
                        .on_press(State::export_selected)
                        .build(k)
                        .key("export-saved"),
                )
                .child(
                    Button::new("Удалить")
                        .variant(ui::ButtonVariant::Danger)
                        .disabled(!s.may_trash())
                        .help("Перенести закрытый файл в папку восстановления")
                        .on_press(State::trash_selected)
                        .build(k)
                        .key("trash"),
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
                    text(format!("Найдено · {}", files.visible.len()))
                        .font(k.ty.text_small)
                        .color(k.c.text_muted)
                        .grow(1.),
                )
                .child(types)
                .child(
                    Button::new("Предложить код")
                        .disabled(s.read.is_busy())
                        .help(
                            "Использовать подразделение и сегменты кода из настроек открытой формы",
                        )
                        .on_press(State::propose)
                        .build(k)
                        .key("suggest-id"),
                )
                .child(
                    ui::text_field(&files.code, "Код нового документа")
                        .placeholder(format!("Например, {kind}-002"))
                        .on_edit(|s: &mut State| &mut s.files.code)
                        .build(k)
                        .key("new-id")
                        .w(235.),
                )
                .child(
                    Button::new("Создать")
                        .disabled(s.job.is_some() || files.code.text.trim().is_empty())
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            s.request(
                                Action::New(
                                    s.files.kind.clone().unwrap_or_else(|| "ST".into()),
                                    s.files.code.text.trim().into(),
                                ),
                                tx,
                            )
                        })
                        .build(k)
                        .key("new"),
                ),
        );
    ui::context_menu("file-actions", panel, files.menu)
        .item(
            ui::MenuItem::new("Открыть")
                .aria_disabled(disabled)
                .on_select_tx(State::open_selected),
        )
        .item(
            ui::MenuItem::new("Экспорт в DOCX")
                .aria_disabled(disabled)
                .on_select(State::export_selected),
        )
        .item(
            ui::MenuItem::new("Копировать код").on_select_tx(|s: &mut State, tx| {
                if let Some(row) = s.selected_file() {
                    tx.copy(&row.id);
                }
                s.files.menu = None;
            }),
        )
        .item(
            ui::MenuItem::new("Удалить")
                .danger(true)
                .aria_disabled(!s.may_trash())
                .on_select_tx(State::trash_selected),
        )
        .on_close(|s: &mut State| s.files.menu = None)
        .build(k, layer)
}
