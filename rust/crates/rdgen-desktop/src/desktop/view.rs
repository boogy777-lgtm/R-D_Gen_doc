use super::{Action, State, files, form};
use apple_kit::{self as ui, Button, ButtonVariant, Dialog, Kit, Switch};
use rune::{Cx, El, Tx, col, row, text};

const TABS: [&str; 4] = ["Документ", "Настройки", "Документы", "Markdown"];

fn preview(s: &State, k: &Kit, height: f32) -> El {
    ui::panel(k).child(super::preview::controls(s, k)).child(
        ui::text_editor(&s.preview, "Markdown текущей формы")
            .rows(14)
            .max_height((height - 232.).max(200.))
            .read_only(true)
            .on_edit(|s: &mut State| &mut s.preview)
            .build(k)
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
    } else {
        tx.focus(if s.tab == 2 { "saved" } else { "tabs" }, true);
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
            col().w_full().h_full().padding(36.).gap(12.).fill(k.c.page)
            .child(s.brand.logo(160.))
            .child(text(heading).font(k.ty.ui_medium).color(k.c.text_base))
            .child(text(description).wrap().w_full().role(if state.is_err() { "alert" } else { "status" }).color(k.c.text_base))
            .child(text(if state.is_err() { "Устраните причину и перезапустите редактор. Для выбора другой папки укажите --workspace." } else { "" }).wrap().color(k.c.text_muted)),
            Vec::new(),
        );
    }
    let doc = s.workspace.document();
    let mut layer = Vec::new();
    discard(s, k, &mut layer);
    super::dialogs::show(s, k, &mut layer);
    let status = if s.dirty() {
        "изменён"
    } else if s.workspace.path().is_none() {
        "новый"
    } else {
        "сохранён"
    };
    let title = format!("{}   ·   Ред. {}", doc.doc_id(), doc.revision());
    let toolbar = ui::toolbar("Документ")
        .h(34.)
        .child(s.brand.logo(160.))
        .child(
            text(&title)
                .help_when_truncated(&title)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate_fade()
                .min_w(0.)
                .grow(1.),
        )
        .child(text(status).color(k.c.text_muted).font(k.ty.text_small));
    let controls = (dark, s.tab == 2, s.job.is_some(), s.release.is_some());
    let toolbar = toolbar.child(rune::memo("editor-buttons", controls, || buttons(s, k)));
    let tabs = rune::memo("editor-tabs", (dark, s.tab, s.job.is_some()), || {
        tab_strip(s, k, dark)
    });
    let page = match s.tab {
        0 => form::document(s, k),
        1 => form::settings(s, k, &mut layer),
        2 => files::render(s, k, &mut layer),
        _ => preview(s, k, cx.window_size().1),
    };
    let (message, error) = match &s.message {
        Err(err) => (err.as_str(), true),
        Ok(_) if s.job.is_some() => (s.job.as_ref().expect("pending job").status, false),
        Ok(_) if s.read.is_busy() => ("Чтение данных…", false),
        Ok(msg) if !msg.is_empty() => (msg.as_str(), false),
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
        .gap(14.)
        .padding(18.)
        .fill(k.c.page)
        .child(toolbar)
        .child(tabs)
        .child(
            col()
                .w_full()
                .grow(1.)
                .min_h(0.)
                .child(
                    page.key(format!("page-{}", s.tab))
                        .w_full()
                        .grow(1.)
                        .min_h(0.),
                )
                .key("content")
                .w_full()
                .role("tabpanel")
                .label(TABS[s.tab])
                .grow(1.)
                .min_h(0.),
        )
        .child(
            text(message)
                .wrap()
                .w_full()
                .font(k.ty.text_small)
                .role(if error { "alert" } else { "status" })
                .color(if error { k.c.danger.fg } else { k.c.text_muted }),
        );
    ui::root(body, layer)
}

fn buttons(s: &State, k: &Kit) -> El {
    let mut group = row().gap(12.).center_y().child(
        Button::new("Файл")
            .help("Открыть Markdown или экспортировать копию")
            .disabled(s.job.is_some())
            .on_press(|s: &mut State| s.dialog = Some(super::dialogs::Sheet::File))
            .build(k)
            .key("file"),
    );
    group = group.child(
        Button::new("О программе")
            .variant(ButtonVariant::Ghost)
            .shortcut("F1")
            .on_press(|s: &mut State| s.dialog = Some(super::dialogs::Sheet::About))
            .build(k)
            .key("about"),
    );
    if s.release.is_some() {
        group = group.child(
            Button::new("Выпуск")
                .help("Путь к последнему выпуску и папка с файлами")
                .on_press(|s: &mut State| s.dialog = Some(super::dialogs::Sheet::Release))
                .build(k)
                .key("release"),
        );
    }
    if s.tab != 2 {
        group = group
            .child(
                Button::new("Сохранить")
                    .help("Сохранить Markdown")
                    .shortcut("mod+s")
                    .disabled(s.job.is_some())
                    .on_press(State::save)
                    .build(k)
                    .key("save"),
            )
            .child(
                Button::new("Word из формы")
                    .help("Создать выпуск из текущей формы")
                    .shortcut("mod+e")
                    .variant(ButtonVariant::Submit)
                    .disabled(s.job.is_some())
                    .on_press(|s: &mut State| s.export(None))
                    .build(k)
                    .key("export-form"),
            );
    }
    group
}

fn tab_strip(s: &State, k: &Kit, dark: bool) -> El {
    let check = if s.tab == 2 {
        text("Список файлов")
            .font(k.ty.text_small)
            .color(k.c.text_muted)
            .w(133.)
    } else {
        Button::new("Проверить поля")
            .disabled(s.job.is_some())
            .on_press(State::validate)
            .build(k)
            .key("validate")
    };
    row()
        .gap(12.)
        .w_full()
        .center_y()
        .child(
            ui::tabs(k, &TABS, s.tab, "content", |s: &mut State, i, _| {
                s.set_tab(i)
            })
            .key("tabs")
            .grow(1.)
            .min_w(0.)
            .flex_basis(0.),
        )
        .child(check)
        .child(
            Switch::new(dark)
                .label("Тёмная тема")
                .on_toggle(move |s: &mut State| s.override_dark = Some(!dark))
                .build(k)
                .key("dark"),
        )
}
