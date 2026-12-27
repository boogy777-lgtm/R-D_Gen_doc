use super::{LOG, PURPOSE, SCOPE, State, TERMS, TITLE};
use apple_kit::{self as ui, Button, Checkbox, Kit, Tree};
use document_core::Command;
use rune::{El, Tx, col, el, row, text};

pub(super) fn input(s: &State, k: &Kit, key: &str, label: &str, rows: usize) -> El {
    let buffer = &s.inputs[key];
    let bind = key.to_owned();
    let update = key.to_owned();
    let field = if rows > 1 {
        ui::text_editor(buffer, label)
            .rows(rows)
            .max_height(225.)
            .placeholder("Введите текст")
            .on_edit(move |s: &mut State| s.inputs.get_mut(&bind).expect("bound field"))
            .on_change(move |s: &mut State, _| s.changed(&update))
            .build(k)
    } else {
        ui::text_field(buffer, label)
            .placeholder(label)
            .on_edit(move |s: &mut State| s.inputs.get_mut(&bind).expect("bound field"))
            .on_change(move |s: &mut State, _| s.changed(&update))
            .build(k)
    };
    ui::field(
        k,
        label,
        s.rejected.get(key).map(String::as_str),
        field.key(format!("field-{key}")),
    )
}

fn pair(left: El, right: El) -> El {
    row()
        .w_full()
        .gap(12.)
        .child(left.grow(1.).flex_basis(0.).min_w(0.))
        .child(right.grow(1.).flex_basis(0.).min_w(0.))
}

fn collection(s: &State, k: &Kit, log: bool) -> El {
    let doc = s.workspace.document();
    let mut fields = col().w_full().gap(12.);
    if log {
        fields = fields
            .child(pair(
                input(s, k, "date", "Дата (ДД.ММ.ГГГГ)", 1),
                input(s, k, "author", "Автор", 1),
            ))
            .child(pair(
                input(s, k, "reviewer", "Проверил", 1),
                input(s, k, "description", "Описание изменений", 1),
            ));
    } else {
        fields = fields.child(input(s, k, "term", "Термин", 1)).child(input(
            s,
            k,
            "definition",
            "Определение",
            1,
        ));
    }
    fields = fields.child(
        row().justify_end().w_full().child(
            Button::new(if log {
                "Добавить редакцию"
            } else {
                "Добавить термин"
            })
            .on_press(move |s: &mut State| s.append(log))
            .build(k)
            .key("append"),
        ),
    );
    if log {
        for entry in doc.change_log().iter().rev() {
            fields = fields.child(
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
    } else {
        for term in doc.terms() {
            fields = fields.child(
                text(format!("{} — {}", term.term, term.definition))
                    .font(k.ty.text_small)
                    .color(k.c.text_muted)
                    .wrap()
                    .w_full(),
            );
        }
    }
    fields
}

pub(super) fn document(s: &State, k: &Kit) -> El {
    let nav = Tree::new(
        |s: &State| &s.tree,
        |s: &mut State| &mut s.tree,
        |label| label,
    )
    .name("Разделы")
    .on_select(|s: &mut State, id, _| {
        s.active = id.into();
        s.message = Ok(String::new());
    })
    .scroll_bar(true)
    .build(s, k)
    .grow(1.)
    .min_h(0.);
    let sidebar = ui::panel(k)
        .w(278.)
        .child(
            text("Содержание")
                .font(k.ty.ui_medium)
                .color(k.c.text_muted),
        )
        .child(nav)
        .child(
            Button::new("Добавить раздел")
                .on_press(|s: &mut State, tx: &mut Tx| s.add_section(false, tx))
                .build(k)
                .key("add-section"),
        );
    let fields = match s.active.as_str() {
        TERMS | LOG => collection(s, k, s.active == LOG),
        PURPOSE | SCOPE => input(
            s,
            k,
            &s.active,
            s.tree.get(&s.active).expect("active item"),
            8,
        ),
        id => col()
            .gap(12.)
            .w_full()
            .child(input(s, k, &format!("{id}.title"), "Заголовок раздела", 1))
            .child(input(s, k, &format!("{id}.body"), "Текст раздела", 5)),
    };
    let mut panel = ui::panel(k)
        .grow(1.)
        .min_w(0.)
        .child(input(s, k, TITLE, "Название документа", 1))
        .child(ui::scroll_view(k, fields.padding(2.)).key(format!("input-{}", s.active)));
    if let Some(section) = s
        .workspace
        .document()
        .sections()
        .iter()
        .find(|v| v.id == s.active)
    {
        let at_limit = section.number.split('.').count() >= 5;
        panel = panel.child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(format!("Раздел {}", section.number))
                        .font(k.ty.ui_medium)
                        .color(k.c.text_muted),
                )
                .child(el().grow(1.))
                .child(
                    Button::new(if at_limit {
                        "Достигнут 5-й уровень"
                    } else {
                        "Добавить подраздел"
                    })
                    .disabled(at_limit)
                    .on_press(|s: &mut State, tx: &mut Tx| s.add_section(true, tx))
                    .build(k)
                    .key("add-child"),
                ),
        );
    }
    row().gap(14.).w_full().child(sidebar).child(panel)
}

pub(super) fn settings(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    let catalog = &s.references;
    let kind = s.workspace.document().doc_type();
    let label = catalog
        .rows
        .get("types")
        .and_then(|rows| rows.iter().find(|r| r.code == kind))
        .map_or(kind, |r| r.label.as_str());
    let mut fields = col().gap(14.).padding(2.).w_full();
    if let Some(err) = &catalog.error {
        fields = fields.child(
            text(format!("{err} Последние доступные значения сохранены."))
                .color(k.c.danger.fg)
                .font(k.ty.text_small)
                .wrap()
                .w_full(),
        );
    }
    let mut render_field = |key: &'static str, label: &str| match key {
        "meta.department"
        | "meta.approver_role"
        | "meta.status"
        | "meta.division_code"
        | "meta.discipline_code" => super::references::picker(s, k, key, label, layer),
        _ => input(s, k, key, label, 1),
    };
    for [(a, al), (b, bl)] in [
        [
            ("meta.approver", "Утверждающий"),
            ("meta.protocol", "Протокол"),
        ],
        [
            ("meta.approver_role", "Должность утверждающего"),
            ("meta.department", "Подразделение"),
        ],
        [("meta.owner", "Владелец"), ("meta.status", "Статус")],
        [
            ("body.primary_training", "Первичное обучение"),
            ("body.recurrent_training", "Повторное обучение"),
        ],
        [
            ("body.parent_document", "Родительский документ"),
            ("meta.footer_text", "Нижний колонтитул"),
        ],
    ] {
        fields = fields.child(pair(render_field(a, al), render_field(b, bl)));
    }
    for (flag, field, label) in [
        (
            "meta.division_enabled",
            "meta.division_code",
            "Подразделение",
        ),
        (
            "meta.discipline_enabled",
            "meta.discipline_code",
            "Дисциплина",
        ),
        ("meta.index_enabled", "meta.index_code", "Индекс"),
        ("meta.language_enabled", "meta.language_code", "Язык"),
    ] {
        let enabled = s
            .workspace
            .document()
            .field(flag)
            .and_then(|v| v.as_bool())
            .unwrap_or_default();
        let check = Checkbox::new(enabled)
            .label(label)
            .on_toggle(move |s: &mut State| {
                s.schedule_draft();
                s.message = s
                    .workspace
                    .apply(Command::Set {
                        field: flag.into(),
                        value: (!enabled).into(),
                    })
                    .map(|_| String::new());
            })
            .build(k)
            .key(flag);
        fields = fields.child(pair(check, render_field(field, "Код")));
    }
    let mut heading = row().w_full().center_y().gap(14.).child(
        text(format!("Реквизиты · {label}"))
            .font(k.ty.ui_medium)
            .color(k.c.text_base)
            .grow(1.)
            .min_w(0.)
            .truncate_fade(),
    );
    if catalog.pending > 0 {
        heading = heading.child(
            Button::new(format!("Дополнить справочники · {}", catalog.pending))
                .disabled(catalog.error.is_some() || catalog.busy)
                .on_press(|s: &mut State| s.references.sync())
                .build(k)
                .key("catalog-sync"),
        );
    } else if !catalog.rows.is_empty() {
        heading = heading.child(
            text("Справочники Obsidian")
                .font(k.ty.text_small)
                .color(k.c.text_muted),
        );
    }
    ui::panel(k)
        .child(heading)
        .child(ui::scroll_view(k, fields).key("settings"))
}
