use super::{Action, State};
use crate::workspace::Saved;
use apple_kit::{self as ui, Button, Cell, Kit, SortDir, Table, TableColumn, TableState};
use rune::{El, PointerPress, TextEdit, Tx, row, text};
use std::borrow::Cow;

const COLUMNS: [&str; 6] = [
    "Код",
    "Название",
    "Редакция",
    "Введён",
    "Обновлён (UTC)",
    "Путь",
];

fn cell<'a>(row: &'a Saved, column: &str) -> &'a str {
    match column {
        "Код" => &row.id,
        "Название" => &row.title,
        "Редакция" => &row.revision,
        "Введён" => &row.date,
        "Обновлён (UTC)" => &row.updated,
        _ => &row.path,
    }
}

#[derive(Default)]
pub(super) struct Files {
    pub(super) code: TextEdit,
    pub(super) menu: Option<PointerPress>,
    kind: Option<String>,
    proposed: Option<(String, Vec<document_core::Command>)>,
    search: TextEdit,
    table: TableState,
    list: Vec<Saved>,
    visible: Vec<usize>,
}

impl Files {
    pub(super) fn reset_code(&mut self) {
        self.code = TextEdit::default();
        self.proposed = None;
    }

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
    fn suggestion(&self, kind: &str, reserve_current: bool) -> String {
        let doc = self.workspace.document();
        let department = self.references.department_code(doc.meta("department"));
        let mut taken = std::collections::BTreeSet::new();
        if reserve_current {
            taken.insert(doc.doc_id().to_uppercase());
        }
        for row in &self.files.list {
            taken.insert(row.id.to_uppercase());
            if let Some(stem) = std::path::Path::new(&row.path).file_stem() {
                taken.insert(stem.to_string_lossy().to_uppercase());
            }
        }
        (1..)
            .map(|seq| doc.proposed_id(kind, department, seq))
            .find(|id| !taken.contains(&id.to_uppercase()))
            .expect("one free code")
    }

    pub(super) fn may_recode(&self) -> bool {
        self.workspace.path().is_none()
            && self.drafts.source.is_none()
            && self.workspace.document().imported_source().is_none()
            && self.job.is_none()
    }

    pub(super) fn regenerate(&mut self) {
        if !self.may_recode() {
            return;
        }
        let value = self.suggestion(self.workspace.document().doc_type(), false);
        if self.inputs[super::CODE].text != value {
            self.inputs.insert(super::CODE.into(), TextEdit::new(value));
            self.schedule_draft();
            self.apply_code();
        }
        self.automatic_code = true;
    }

    pub(super) fn apply_code(&mut self) {
        let id = self.inputs[super::CODE].text.clone();
        let change = if self.may_recode()
            && storage::safe_name(&id)
            && storage::safe_name(&format!("{id}.docx"))
        {
            self.workspace
                .apply(document_core::Command::DocumentCode {
                    previous: self.workspace.document().doc_id().into(),
                    value: id,
                })
                .map(|_| ())
        } else {
            Err("Проверьте код документа и длину имени файла.".to_owned())
        };
        match change {
            Ok(()) => {
                self.rejected.remove(super::CODE);
            }
            Err(error) => {
                self.rejected.insert(super::CODE.into(), error.clone());
                self.message = Err(error);
            }
        }
    }

    fn propose(&mut self, tx: &mut Tx) {
        let suggestion = self.suggestion(self.files.kind.as_deref().unwrap_or("ST"), true);
        self.files.proposed = Some((suggestion.clone(), self.numbering_fields()));
        self.files.code = TextEdit::new(suggestion);
        tx.focus("new-id", true);
        tx.select_all_text("new-id");
        self.message =
            Ok("Предложен код по реквизитам формы. Перед созданием его можно изменить.".into());
    }

    /// Only numbering fields follow an accepted suggestion. Never copy a
    /// previous document's approval, author, history or contents to a new form.
    pub(super) fn proposed_fields(
        &self,
        kind: &str,
        id: &str,
    ) -> Option<Vec<document_core::Command>> {
        let (proposed, fields) = self.files.proposed.as_ref()?;
        (proposed == id && self.files.kind.as_deref().unwrap_or("ST") == kind)
            .then(|| fields.clone())
    }

    fn numbering_fields(&self) -> Vec<document_core::Command> {
        let doc = self.workspace.document();
        [
            "meta.department",
            "meta.division_enabled",
            "meta.division_code",
            "meta.discipline_enabled",
            "meta.discipline_code",
            "meta.index_enabled",
            "meta.index_code",
            "meta.language_enabled",
            "meta.language_code",
        ]
        .into_iter()
        .filter_map(|field| {
            Some(document_core::Command::Set {
                field: field.into(),
                value: doc.field(field)?,
            })
        })
        .collect()
    }

    fn create_selected_type(&mut self, tx: &mut Tx) {
        let id = self.files.code.text.trim();
        if self.job.is_none() && !id.is_empty() {
            self.request(
                Action::New(
                    self.files.kind.clone().unwrap_or_else(|| "ST".into()),
                    id.into(),
                ),
                tx,
            );
        }
    }

    fn selected_file(&self) -> Option<&Saved> {
        let path = self.files.table.selected().next()?;
        self.files.list.iter().find(|row| row.path == path)
    }

    pub(super) fn copy_selected(&mut self, tx: &mut Tx) {
        self.files.menu = None;
        if let Some(row) = self.selected_file() {
            super::dialogs::copy(tx, row.id.clone());
        }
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

    fn export_selected_as(&mut self, tx: &mut Tx) {
        self.files.menu = None;
        if let Some(row) = self.selected_file().cloned() {
            super::picker::save(self, tx, true, Some(row));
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
            let label = name.map(|r| r.label.as_str()).unwrap_or(code);
            opt.detail(format!("{} · {label}", level(code)))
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
    .on_choose(|s: &mut State, id: &str, tx: &mut Tx| {
        s.files.kind = Some(id.into());
        s.references.open = None;
        if s.files.proposed.is_some() {
            s.propose(tx);
        }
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
        let column = TableColumn::new(key, key).row_header(i == 0).sortable();
        table = table.column(if matches!(i, 1 | 5) {
            column.flex(if i == 1 { 2. } else { 1. }).min(110.)
        } else {
            column.width([126., 0., 104., 106., 162., 0.][i]).min(90.)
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
        .keyboard_resize(true)
        .fit_on_double_click(true)
        .on_reorder(|s, from, to, _| {
            s.message = Ok(format!(
                "Столбец {} перемещён на позицию {}.",
                from + 1,
                to + 1
            ));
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
        .on_secondary_press(|s: &mut State, p, _| {
            if s.selected_file().is_some() {
                s.files.menu = Some(p);
            }
        })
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
                        .on_change(|s: &mut State, _| s.files.proposed = None)
                        .on_submit(State::create_selected_type)
                        .build(k)
                        .key("new-id")
                        .w(235.),
                )
                .child(
                    Button::new("Создать")
                        .disabled(s.job.is_some() || files.code.text.trim().is_empty())
                        .on_press(State::create_selected_type)
                        .build(k)
                        .key("new"),
                ),
        );
    ui::context_menu("file-actions", panel, files.menu)
        .label("Действия с выбранным документом")
        .focus_return("saved")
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
            ui::MenuItem::new("Сохранить DOCX как…")
                .aria_disabled(disabled)
                .on_select_tx(State::export_selected_as),
        )
        .item(ui::MenuItem::new("Копировать код").on_select_tx(State::copy_selected))
        .item(
            ui::MenuItem::new("Удалить")
                .danger(true)
                .aria_disabled(!s.may_trash())
                .on_select_tx(State::trash_selected),
        )
        .on_close(|s: &mut State| s.files.menu = None)
        .build(k, layer)
}

fn level(kind: &str) -> String {
    let n = document_io::templates::hms_level(kind);
    if n < 0 {
        "Вне HMS".into()
    } else {
        format!("HMS {n}")
    }
}

pub(super) fn templates_page(s: &State, k: &Kit) -> El {
    let mut fields = rune::col().w_full().gap(6.);
    for &kind in document_core::TYPES {
        let profile = s.config.profiles.iter().find(|p| p.doc_type == kind);
        let source = match profile.map(|p| p.name.as_str()) {
            Some("synthetic") => "Тестовый шаблон",
            Some(name) => name,
            None => "Встроенная форма",
        };
        let source = s
            .references
            .rows
            .get("types")
            .and_then(|rows| rows.iter().find(|row| row.code == kind))
            .map_or_else(
                || source.to_owned(),
                |row| format!("{} · {source}", row.label),
            );
        fields = fields.child(
            row()
                .w_full()
                .gap(10.)
                .center_y()
                .child(
                    Button::new(format!("{kind} · {}", level(kind)))
                        .disabled(s.config.loading.is_busy() || s.read.is_busy())
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.files.kind = Some(kind.into());
                            s.dialog = None;
                            s.propose(tx);
                        })
                        .build(k)
                        .key(format!("template-{kind}"))
                        .w(146.),
                )
                .child(
                    text(&source)
                        .help_when_truncated(&source)
                        .font(k.ty.text_small)
                        .color(k.c.text_muted)
                        .min_w(0.)
                        .grow(1.)
                        .truncate_fade(),
                ),
        );
    }
    if let Some(e) = &s.config.issue {
        fields = fields.child(
            text(e)
                .help_when_truncated(e)
                .color(k.c.danger.fg)
                .role("alert")
                .truncate_fade()
                .w_full(),
        );
    }
    fields
}
