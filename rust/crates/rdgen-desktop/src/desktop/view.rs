use super::{Action, State, files, form};
use apple_kit::{self as ui, Badge, BadgeVariant, Button, ButtonVariant, Dialog, Kit, Switch};
use rune::{Cx, El, TextStyle, Tx, col, el, row, text};

const TABS: [&str; 4] = ["Документ", "Настройки", "Документы", "Markdown"];

fn preview(s: &State, k: &Kit, height: f32) -> El {
    ui::panel(k).child(super::preview::controls(s, k)).child(
        ui::input_frame(
            k,
            ui::text_editor(&s.preview, "Markdown текущей формы")
                .rows(14)
                .max_height((height - 232.).max(200.))
                .read_only(true)
                .on_edit(|s: &mut State| &mut s.preview)
                .build(k),
            false,
        )
        .key("preview")
        .min_h(0.)
        .grow(1.),
    )
}

fn cancel(s: &mut State, tx: &mut Tx) {
    s.pending = None;
    if s.tab == 0
        && let Some(key) = &s.last_field
    {
        tx.focus(format!("field-{key}"), true);
    } else if s.tab == 2 {
        tx.focus("saved", true);
    } else {
        tx.focus(format!("segment{}", s.tab), true);
    }
}

fn discard(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let title = match &s.pending {
        None => return,
        Some(Action::Recover(_)) => "Открыть черновик без сохранения?",
        Some(Action::Trash(_)) => "Убрать файл из документов?",
        Some(Action::Open(_) | Action::Import(_)) => "Открыть файл без сохранения?",
        Some(Action::New(..)) => "Создать документ без сохранения?",
        Some(Action::Remove(_)) => "Удалить выбранную запись?",
        Some(Action::RemoveSection(_)) => "Удалить раздел?",
        Some(Action::RemoveRevision(_)) => "Удалить последнюю редакцию?",
        Some(Action::Quit) => "Выйти без сохранения?",
    };
    let deleting = matches!(
        s.pending,
        Some(
            Action::Remove(_)
                | Action::RemoveSection(_)
                | Action::RemoveRevision(_)
                | Action::Trash(_)
        )
    );
    let detail;
    let description = match &s.pending {
        Some(Action::Trash(file)) => {
            detail = format!(
                "{}\nФайл переместится в папку восстановления .rdgen-state/trash. Открытая форма останется без изменений.",
                file.path
            );
            &detail
        }
        Some(Action::RemoveSection(_)) => {
            "Раздел будет удалён со всеми подразделами. Остальные разделы получат новые номера."
        }
        Some(Action::RemoveRevision(_)) => {
            "Номер, автор и дата в реквизитах вернутся к значениям предыдущей редакции. Если это единственная запись, реквизиты будут сброшены."
        }
        Some(Action::Remove(document_core::NodeId::Appendix(_))) => {
            "Приложение и его таблицы будут удалены из формы. Номера остальных приложений и таблиц обновятся."
        }
        Some(Action::Remove(_)) => {
            "Запись будет удалена из формы. Номера остальных записей обновятся."
        }
        _ => {
            "Нажмите «Сохранить», чтобы записать изменения и продолжить. Если выбрать «Не сохранять», изменения формы будут потеряны."
        }
    };
    let mut buttons = row().gap(10.).padding(14.).w_full().justify_end().child(
        Button::new("Отмена")
            .on_press(cancel)
            .build(k)
            .key("cancel"),
    );
    if matches!(s.pending, Some(Action::Quit)) {
        buttons = buttons.child(
            Button::new("Оставить черновик")
                .on_press(State::keep_draft)
                .build(k)
                .key("keep-draft"),
        );
    }
    if !deleting {
        buttons = buttons.child(
            Button::new("Сохранить")
                .variant(ButtonVariant::Submit)
                .on_press(State::save_and_continue)
                .build(k)
                .key("save-continue"),
        );
    }
    let confirm = Button::new(if deleting {
        "Удалить"
    } else {
        "Не сохранять"
    })
    .variant(ButtonVariant::Danger)
    .on_press(State::confirm)
    .build(k)
    .key("discard-confirm");
    Dialog::new("discard", title)
        .description(description)
        .fit()
        .width(625.)
        .close_label("Закрыть")
        .open(true)
        .on_close_tx(cancel)
        .child(buttons.child(confirm))
        .build(k, layer);
}

pub(super) fn render(s: &State, cx: &mut Cx<State>) -> El {
    cx.press_on_return();
    let dark = s.override_dark.unwrap_or_else(|| cx.system_dark());
    let k = if dark { &s.dark } else { &s.light };
    if let Some(state) = &s.startup {
        let (heading, description) = match state {
            Ok(()) => (
                "Подготовка рабочей папки",
                "Проверяем базы данных и справочники…",
            ),
            Err(detail) => ("Не удалось открыть рабочую папку", detail.as_str()),
        };
        return ui::root(
            col().key("startup").w_full().h_full().padding(36.).gap(12.).fill(k.c.page)
            .child(s.brand.mark())
            .child(text(heading).font(k.ty.ui_medium).color(k.c.text_base))
            .child(text(description).wrap().w_full().role(if state.is_err() { "alert" } else { "status" }).color(k.c.text_base))
            .child(text(if state.is_err() { "Устраните причину и перезапустите редактор. Для выбора другой папки укажите --workspace." } else { "" }).wrap().color(k.c.text_muted)),
            Vec::new(),
        );
    }
    let mut layer = Vec::new();
    discard(s, k, &mut layer);
    super::dialogs::show(s, k, &mut layer);
    let (width, height) = cx.window_size();
    let controls = (
        dark,
        s.tab == 2,
        s.job.is_some(),
        s.release.is_some(),
        s.word_draft,
    );
    let toolbar = rune::memo("editor-buttons", controls, || buttons(s, k));
    let tabs = rune::memo("tabs", (dark, s.tab), || {
        ui::tabs(k, &TABS, s.tab, "content", |s: &mut State, i, _| {
            s.set_tab(i)
        })
    });
    let page = match s.tab {
        0 => form::document(s, k, width),
        1 => form::settings(s, k, &mut layer),
        2 => files::render(s, k, &mut layer),
        _ => preview(s, k, height),
    };
    let (message, error) = match &s.message {
        Err(err) => (err.as_str(), true),
        Ok(_) if s.job.is_some() => (s.job.as_ref().expect("pending job").status, false),
        Ok(_) if s.read.is_busy() => ("Чтение данных…", false),
        Ok(msg) if !msg.is_empty() => (msg.as_str(), false),
        _ if s.tab == 0 && s.outline_focused => {
            (s.tree.get(&s.active).map_or("", String::as_str), false)
        }
        _ if s.tab != 2 && !s.drafts.status.is_empty() => (&s.drafts.status[..], false),
        _ if s.tab == 2 => (
            "Enter открывает выбранный файл. Для экспорта с диска выберите строку и нажмите «Word с диска».",
            false,
        ),
        _ => (
            s.workspace
                .path()
                .unwrap_or("Для выбора типа и кода откройте вкладку «Документы»."),
            false,
        ),
    };
    let body = col()
        .w_full()
        .h_full()
        .fill(k.c.page)
        .child(toolbar)
        .child(
            col()
                .w_full()
                .px(12.)
                .py(6.)
                .gap(8.)
                .grow(1.)
                .min_h(0.)
                .child(document_header(s, k))
                .child(navigation(s, k, tabs))
                .child(
                    col()
                        .key("content")
                        .role("tabpanel")
                        .label(TABS[s.tab])
                        .w_full()
                        .grow(1.)
                        .min_h(0.)
                        .child(
                            page.key(format!("page-{}", s.tab))
                                .w_full()
                                .grow(1.)
                                .min_h(0.),
                        ),
                ),
        )
        .child(
            row().w_full().px(16.).pb(6.).child(
                text(message)
                    .wrap()
                    .w_full()
                    .font(k.ty.text_xsmall)
                    .role(if error { "alert" } else { "status" })
                    .color(if error { k.c.danger.fg } else { k.c.text_muted }),
            ),
        );
    ui::root(body, layer)
}

fn document_header(s: &State, k: &Kit) -> El {
    let doc = s.workspace.document();
    let code = if doc.doc_id().is_empty() {
        "Без кода".to_owned()
    } else {
        format!("№ {}", doc.doc_id())
    };
    let title = if doc.title().trim().is_empty() {
        "Без названия"
    } else {
        doc.title()
    };
    row()
        .key("document-header")
        .w_full()
        .h(36.)
        .center_y()
        .gap(12.)
        .px(4.)
        .child(
            Badge::new(&code)
                .colors(k.c.info.bg, k.c.info.fg, None)
                .font(k.ty.ui_medium)
                .truncate()
                .a11y_label(format!("Документ {code}"))
                .build(k)
                .max_w(240.)
                .help(code),
        )
        .child(
            text(title)
                .key("document-title")
                .help_when_truncated(title)
                .role("heading")
                .font(TextStyle::new(k.text_size(17.), 600.))
                .color(k.c.text_strong)
                .truncate()
                .min_w(0.)
                .grow(1.),
        )
}

fn navigation(s: &State, k: &Kit, tabs: El) -> El {
    let doc = s.workspace.document();
    let (status, variant) = if s.dirty() {
        ("Изменён", BadgeVariant::Warning)
    } else if s.workspace.path().is_none() {
        ("Новый", BadgeVariant::Subtle)
    } else {
        ("Сохранён", BadgeVariant::Success)
    };
    let revision = doc.change_log().last().map_or_else(
        || "Нет записей в ЛРИ".to_owned(),
        |last| format!("Редакция № {} от {}", last.revision, last.date),
    );
    row()
        .w_full()
        .center_y()
        .gap(12.)
        .pr(4.)
        .child(tabs)
        .child(el().grow(1.))
        .child(
            Badge::new(status)
                .variant(variant)
                .font(k.ty.text_small)
                .build(k)
                .key("document-status"),
        )
        .child(
            text(&revision)
                .key("revision")
                .font(k.ty.text_small)
                .color(k.c.text_muted)
                .help_when_truncated(&revision)
                .max_w(270.)
                .truncate(),
        )
}

fn buttons(s: &State, k: &Kit) -> El {
    let dark = k.dark;
    let mut group = ui::toolbar("Документ")
        .gap(6.)
        .px(12.)
        .h(50.)
        .fill(k.c.layer_01)
        .border_sides([0., 0., 1., 0.], k.c.border_muted)
        .child(s.brand.logo_tile(k, 112., "logo"))
        .child(el().w(1.).h(20.).mx(2.).fill(k.c.border_muted))
        .child(
            Button::new("Файл")
                .icon(&ui::glyphs::FOLDER_OPEN)
                .variant(ButtonVariant::Ghost)
                .help("Открыть Markdown или экспортировать копию")
                .disabled(s.job.is_some())
                .on_press(|s: &mut State| s.dialog = Some(super::dialogs::Sheet::File))
                .build(k)
                .key("file"),
        );
    if s.tab != 2 {
        group = group
            .child(
                Button::new("Сохранить")
                    .variant(ButtonVariant::Ghost)
                    .help("Сохранить Markdown")
                    .shortcut("mod+s")
                    .disabled(s.job.is_some())
                    .on_press(State::save)
                    .build(k)
                    .key("save"),
            )
            .child(
                Button::new("Проверить поля")
                    .icon(&ui::glyphs::CIRCLE_CHECK)
                    .variant(ButtonVariant::Ghost)
                    .disabled(s.job.is_some())
                    .on_press(State::validate)
                    .build(k)
                    .key("validate"),
            )
            .child(
                Button::new("Word из формы")
                    .icon(&ui::glyphs::FILE_TEXT)
                    .help("Создать Word из формы. При пропусках в обязательных полях получится черновик.")
                    .shortcut("mod+e")
                    .variant(ButtonVariant::Submit)
                    .disabled(s.job.is_some())
                    .on_press(|s: &mut State| s.export(None))
                    .build(k)
                    .key("export-form"),
            );
    }
    if s.release.is_some() {
        group = group.child(
            Button::new(if s.word_draft {
                "Черновик"
            } else {
                "Выпуск"
            })
            .help("Показать путь к документу и открыть папку")
            .on_press(|s: &mut State| s.dialog = Some(super::dialogs::Sheet::Release))
            .build(k)
            .key("release"),
        );
    }
    group
        .child(el().grow(1.))
        .child(
            Switch::new(dark)
                .label("Тёмная тема")
                .on_toggle(move |s: &mut State| s.override_dark = Some(!dark))
                .build(k)
                .key("dark"),
        )
        .child(
            ui::IconButton::new(&ui::glyphs::INFO)
                .label("О программе")
                .help("О программе")
                .variant(ui::IconButtonVariant::Ghost)
                .width(32.)
                .height(32.)
                .shortcut("F1")
                .on_press(|s: &mut State| s.dialog = Some(super::dialogs::Sheet::About))
                .build(k)
                .key("about"),
        )
}
