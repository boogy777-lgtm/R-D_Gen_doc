use super::{LOG, PURPOSE, SCOPE, State, TERMS, TITLE};
use apple_kit::{self as ui, Button, Checkbox, Kit, Tree};
use document_core::Command;
use rune::{El, Tx, col, el, row, text};

pub(super) fn input(s: &State, k: &Kit, key: &str, label: &str, rows: usize) -> El {
    // TextEdit hashes the caret, selection, focus and IME preedit as well
    // as the text. An unchanged field can retain its Rune subtree.
    let version = (
        k.dark,
        &s.inputs[key],
        s.rejected.get(key),
        label,
        rows,
        (key == "author").then_some(&s.config.current.author),
    );
    rune::memo(format!("entry-{key}"), version, || {
        ui::field(
            k,
            label,
            s.rejected.get(key).map(String::as_str),
            control(s, k, key, label, rows),
        )
    })
}

pub(super) fn input_with_select(s: &State, k: &Kit, key: &str, label: &str, select: El) -> El {
    // Keep the label and any validation message outside the row of controls.
    let error = s.rejected.get(key).map(String::as_str);
    let mut input = control(s, k, key, label, 1);
    if let Some(message) = error {
        input = input.append_control_description(message);
    }
    let controls = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(input.grow(1.).flex_basis(0.).min_w(0.))
        .child(select);
    ui::field(k, label, error, controls)
}

fn placeholder(s: &State, key: &str, label: &str) -> String {
    use document_core::{NodeId, field_hint};
    let spec = match super::blocks::address(key) {
        Some((NodeId::Appendix(_), "title")) => "body.appendices",
        Some((NodeId::Appendix(_), _)) => "appendix.body",
        Some((NodeId::Table(..), "title")) => "table.title",
        Some((NodeId::Table(..), _)) => "table.body",
        Some((NodeId::Term(_), part)) => part,
        Some((NodeId::Link(_), _)) => "body.related_documents",
        None if key == super::blocks::LINK => "body.related_documents",
        None if key.starts_with('s') && key.ends_with(".title") => "section.title",
        None if key.starts_with('s') && key.ends_with(".body") => "body.sections",
        None => key.strip_prefix("last.").unwrap_or(key),
    };
    let hint = field_hint(spec);
    if key == "author" && !s.config.current.author.trim().is_empty() {
        return format!("{hint} · {}", s.config.current.author);
    }
    if hint.is_empty() { label } else { hint }.to_owned()
}

fn control(s: &State, k: &Kit, key: &str, label: &str, rows: usize) -> El {
    let buffer = &s.inputs[key];
    let error = s.rejected.get(key).map(String::as_str);
    let bind = std::rc::Rc::<str>::from(key);
    let focus_key = bind.clone();
    let update = bind.clone();
    let field = if rows > 1 {
        ui::text_editor(buffer, label)
            .invalid(error.is_some())
            .rows(rows)
            .max_height(225.)
            .placeholder(placeholder(s, key, label))
            .on_edit(move |s: &mut State| s.inputs.get_mut(bind.as_ref()).expect("bound field"))
            .on_change(move |s: &mut State, _| s.changed(&update))
            .build(k)
    } else {
        ui::text_field(buffer, label)
            .invalid(error.is_some())
            .placeholder(placeholder(s, key, label))
            .on_edit(move |s: &mut State| s.inputs.get_mut(bind.as_ref()).expect("bound field"))
            .on_change(move |s: &mut State, _| s.changed(&update))
            .build(k)
    };
    ui::input_frame(k, field, error.is_none())
        .key(format!("field-{key}"))
        .chain_on_focus_within_change(move |s: &mut State, focused, tx| {
            if focused {
                if rows > 1 {
                    tx.scroll_into_view(format!("field-{focus_key}"));
                }
                // Stop automatic numbering as soon as the user focuses the code.
                if focus_key.as_ref() == super::CODE {
                    s.automatic_code = false;
                }
                s.last_field = Some(focus_key.to_string());
            }
        })
}

pub(super) fn pair(left: El, right: El) -> El {
    row()
        .w_full()
        .gap(12.)
        .child(left.grow(1.).flex_basis(0.).min_w(0.))
        .child(right.grow(1.).flex_basis(0.).min_w(0.))
}

fn collection(s: &State, k: &Kit, log: bool) -> El {
    let mut fields = col().w_full().gap(if log { 6. } else { 9. });
    if log {
        fields = fields.child(pair(
            pair(
                input(s, k, "number", "Номер (авто)", 1),
                input(s, k, "date", "ДД.ММ.ГГГГ", 1),
            ),
            pair(
                input(s, k, "author", "Автор", 1),
                input(s, k, "reviewer", "Проверил", 1),
            ),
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
    let add = Button::new(if log {
        "Добавить редакцию"
    } else {
        "Добавить термин"
    })
    .disabled(log && s.revision_invalid())
    .on_press(move |s: &mut State| {
        if log && !s.inputs["number"].text.trim().is_empty() {
            s.dialog = Some(super::dialogs::Sheet::Revision);
        } else {
            s.append(log);
        }
    })
    .build(k)
    .key("append");
    if log {
        fields
            .child(
                row()
                    .w_full()
                    .gap(12.)
                    .child(
                        input(s, k, "description", "Описание изменений", 2)
                            .min_w(0.)
                            .grow(1.),
                    )
                    .child(add.self_end()),
            )
            .child(super::history::revisions(s, k))
    } else {
        fields
            .child(row().justify_end().w_full().child(add))
            .child(super::blocks::terms(s, k))
    }
}

fn sidebar(s: &State, k: &Kit) -> El {
    let focus = k.c.border_focus;
    let nav = Tree::new(
        |s: &State| &s.tree,
        |s: &mut State| &mut s.tree,
        |label| label,
    )
    .name("Разделы")
    .style(ui::outline_style(k))
    // The tree is one tab stop. Show keyboard focus on its current row.
    .row_el(move |_, _, item, row| {
        if item.cursor {
            row.focus_ring_for("tree", 1., -1., focus)
        } else {
            row
        }
    })
    .on_select(|s: &mut State, id, _| {
        s.select_section(id);
        s.message = Ok(String::new());
    })
    .on_toggle(|s: &mut State, _, _, _| s.tree_revision += 1)
    .scroll_bar(true)
    .build(s, k)
    .no_focus_ring()
    // Rune shows clipped labels on hover. Mirror keyboard selection in the status bar.
    .chain_on_focus_within_change(|s: &mut State, focused, _| s.outline_focused = focused)
    .grow(1.)
    .min_h(0.);
    ui::form_panel(k)
        .fill(k.c.layer_01)
        .child(
            text("Содержание")
                .font(k.ty.body_medium)
                .color(k.c.text_strong),
        )
        .child(nav)
        .child(
            Button::new("Добавить раздел")
                .icon(&ui::glyphs::PLUS)
                .on_press(|s: &mut State, tx: &mut Tx| s.add_section(false, tx))
                .build(k)
                .key("add-section"),
        )
}

pub(super) fn document(s: &State, k: &Kit, width: f32) -> El {
    // Don't walk or hash every section on typing. Labels and topology
    // advance the revision, selection and programmatic reveals are separate.
    let outline = (
        k.dark,
        s.tree_revision,
        s.tree.cursor(),
        s.tree.visible_len(),
    );
    let sidebar =
        rune::memo("outline", outline, || sidebar(s, k)).w((width * 0.30).clamp(278., 356.));
    let fields = match s.active.as_str() {
        TERMS | LOG => collection(s, k, s.active == LOG),
        PURPOSE | SCOPE => input(
            s,
            k,
            &s.active,
            s.tree.get(&s.active).expect("active item"),
            8,
        ),
        id if super::blocks::handles(id) => super::blocks::view(s, k),
        id => col()
            .gap(12.)
            .w_full()
            .child(input(s, k, &format!("{id}.title"), "Заголовок раздела", 1))
            .child(input(s, k, &format!("{id}.body"), "Текст раздела", 10)),
    };
    let mut panel = ui::form_panel(k)
        .grow(1.)
        .min_w(0.)
        .child(input(s, k, TITLE, "Название документа", 1))
        .child(
            ui::scroll_view(k, col().w_full().padding(2.).child(fields))
                .key(format!("input-{}", s.active)),
        );
    if let Some(number) = s.active.strip_prefix('s') {
        let at_limit = number.split('.').count() >= 5;
        panel = panel.child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(format!("Раздел {number}"))
                        .font(k.ty.ui_medium)
                        .color(k.c.text_strong),
                )
                .gap(6.)
                .child(el().grow(1.))
                .child(super::structure::moves(s, k, &s.active, true))
                .child(super::structure::remove_section(k))
                .child(
                    Button::new(if at_limit {
                        "5-й уровень"
                    } else {
                        "+ Подраздел"
                    })
                    .disabled(at_limit)
                    .on_press(|s: &mut State, tx: &mut Tx| s.add_section(true, tx))
                    .build(k)
                    .key("add-child"),
                ),
        );
    }
    row().gap(8.).w_full().child(sidebar).child(panel)
}

pub(super) fn settings(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    let catalog = &s.references;
    let kind = s.workspace.document().doc_type();
    let label = catalog
        .rows
        .get("types")
        .and_then(|rows| rows.iter().find(|r| r.code == kind))
        .map_or(kind, |r| r.label.as_str());
    let mut fields = col().gap(9.).padding(2.).w_full();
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
        "meta.language_code" => super::references::language(s, k, layer),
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
            (TITLE, "Название документа"),
        ],
    ] {
        fields = fields.child(pair(render_field(a, al), render_field(b, bl)));
    }
    let doc = s.workspace.document();
    let revision = doc.change_log().last().map_or_else(
        || "Записей пока нет. Добавьте редакцию в самом конце дерева документа.".to_owned(),
        |last| {
            format!(
                "Редакция {} от {} · {}. Дата утверждения совпадает с датой редакции.",
                last.revision, last.date, last.author
            )
        },
    );
    fields = fields
        .child(input(s, k, "meta.footer_text", "Нижний колонтитул", 2))
        .child(ui::group_heading(
            k,
            "Лист регистрации изменений",
            &revision,
        ))
        .child(
            Button::new("Перейти к ЛРИ")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.set_tab(0);
                    s.active = LOG.into();
                    s.tree.select(LOG);
                    s.tree.reveal(LOG, tx);
                    tx.focus("field-date", true);
                })
                .build(k)
                .key("go-log"),
        )
        .child(ui::group_heading(
            k,
            "Код нового документа",
            concat!(
                "Подразделение, отдел, дисциплина, индекс и язык используются кнопкой ",
                "«Предложить код» на вкладке «Документы». Код открытого файла сохраняется."
            ),
        ));
    for (flag, field, label) in [
        ("meta.division_enabled", "meta.division_code", "Отдел"),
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
                if s.automatic_code && s.message.is_ok() {
                    s.regenerate();
                }
            })
            .build(k)
            .key(flag);
        fields = fields.child(if enabled {
            pair(check, render_field(field, &format!("Код · {label}")))
        } else {
            check
        });
    }
    if s.may_recode() {
        let mode = if s.automatic_code {
            "Код формы · авто"
        } else {
            "Код формы · вручную"
        };
        fields = fields.child(pair(
            input(s, k, super::CODE, mode, 1),
            Button::new("Сформировать код")
                .help("До первой записи. Переход в поле кода отключает автоматическое обновление.")
                .on_press(State::regenerate)
                .build(k)
                .key("regenerate"),
        ));
    }
    let mut heading = row().w_full().center_y().gap(14.).child(
        text(format!("Реквизиты · {label}"))
            .font(k.ty.body_medium)
            .color(k.c.text_strong)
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
    heading = heading.child(
        Button::new("Приложение…")
            .disabled(s.job.is_some() || s.config.loading.is_busy())
            .on_press(State::preferences)
            .build(k)
            .key("preferences"),
    );
    if let Some(error) = &s.config.issue {
        fields = fields.child(
            text(error)
                .color(k.c.danger.fg)
                .role("alert")
                .wrap()
                .w_full(),
        );
    }
    ui::form_panel(k)
        .child(heading)
        .child(ui::scroll_view(k, fields).key("settings"))
}
