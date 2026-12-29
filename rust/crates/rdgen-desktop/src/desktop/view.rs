use super::{Action, State, files, form};
use apple_kit::{self as ui, Button, ButtonVariant, Dialog, Kit, Switch};
use rune::{Cx, El, TextStyle, Tx, col, el, row, text};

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
    let controls = (dark, s.tab == 2, s.job.is_some(), s.release.is_some());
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
        .child(rune::memo("brand-strip", dark, || brand_strip(s, k)))
        .child(toolbar)
        .child(
            col()
                .w_full()
                .px(8.)
                .py(4.)
                .gap(4.)
                .grow(1.)
                .min_h(0.)
                .child(document_header(s, k, height < 680.))
                .child(tabs)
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
            row()
                .w_full()
                .px(8.)
                .py(4.)
                .fill(k.c.layer_02)
                .border_sides([1., 0., 0., 0.], k.c.border_muted)
                .child(
                    text(message)
                        .wrap()
                        .w_full()
                        .font(k.ty.text_xsmall)
                        .role(if error { "alert" } else { "status" })
                        .color(if error { k.c.danger.fg } else { k.c.text_base }),
                ),
        );
    ui::root(body, layer)
}

fn brand_strip(s: &State, k: &Kit) -> El {
    let dark = k.dark;
    row()
        .w_full()
        .h(36.)
        .px(12.)
        .gap(12.)
        .center_y()
        .fill(k.c.layer_01)
        .border_sides([0., 0., 1., 0.], k.c.border_muted)
        .child(s.brand.logo(160.).help("Burservis"))
        .child(
            text("Генератор документации")
                .font(k.ty.body_medium)
                .color(k.c.text_muted)
                .grow(1.),
        )
        .child(
            Switch::new(dark)
                .label("Тёмная тема")
                .on_toggle(move |s: &mut State| s.override_dark = Some(!dark))
                .build(k)
                .key("dark"),
        )
}

// On short windows keep the revision beside the document, leaving room for the LRI fields.
fn document_header(s: &State, k: &Kit, compact: bool) -> El {
    let doc = s.workspace.document();
    let status = if s.dirty() {
        "изменён"
    } else if s.workspace.path().is_none() {
        "новый"
    } else {
        "сохранён"
    };
    let revision = doc.change_log().last().map_or_else(
        || "Нет записей в ЛРИ".to_owned(),
        |last| format!("№ {} от {}", last.revision, last.date),
    );
    let badge = row()
        .key("revision")
        .gap(8.)
        .center_y()
        .child(
            row()
                .fill(k.c.bg_icon_button_contrast)
                .radius(12.)
                .px(10.)
                .py(4.)
                .child(
                    text("Последняя редакция")
                        .font(TextStyle::new(12., 600.))
                        .color(k.c.submit_fg),
                ),
        )
        .child(text(revision).font(k.ty.ui_medium).color(k.c.text_accent));
    let code = format!("Документ №{}", doc.doc_id());
    let title = doc.title();
    let header = row()
        .key("document-header")
        .w_full()
        .h(36.)
        .center_y()
        .gap(16.)
        .px(12.)
        .fill(k.c.hover)
        .border(1., k.c.border_active)
        .radius(k.radius.md)
        .child(
            text(&code)
                .help_when_truncated(&code)
                .role("heading")
                .font(TextStyle::new(16., 700.))
                .color(k.c.text_accent)
                .max_w(if compact { 320. } else { 460. })
                .truncate(),
        )
        .child(
            text(title)
                .help_when_truncated(title)
                .color(k.c.text_strong)
                .font(TextStyle::new(16., 400.))
                .truncate()
                .min_w(0.)
                .grow(1.),
        )
        .child(text(status).color(k.c.text_strong).font(k.ty.text_small));
    if compact {
        header.child(badge)
    } else {
        col()
            .w_full()
            .gap(4.)
            .child(
                badge
                    .w_full()
                    .px(12.)
                    .py(6.)
                    .radius(k.radius.md)
                    .fill(if k.dark {
                        k.c.layer_01
                    } else {
                        rune::Color::srgb(0xFFF7ED)
                    })
                    .border_sides([0., 0., 1., 0.], k.c.bg_accent),
            )
            .child(header)
    }
}

fn buttons(s: &State, k: &Kit) -> El {
    let mut group = ui::toolbar("Документ")
        .gap(8.)
        .px(8.)
        .py(4.)
        .fill(k.c.layer_01)
        .border_sides([0., 0., 1., 0.], k.c.border_muted)
        .child(
            Button::new("Файл")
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
                    .help("Сохранить Markdown")
                    .shortcut("mod+s")
                    .disabled(s.job.is_some())
                    .on_press(State::save)
                    .build(k)
                    .key("save"),
            )
            .child(
                Button::new("Проверить поля")
                    .disabled(s.job.is_some())
                    .on_press(State::validate)
                    .build(k)
                    .key("validate"),
            )
            .child(el().w(1.).h(24.).mx(4.).fill(k.c.border_muted))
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
    if s.release.is_some() {
        group = group.child(
            Button::new("Выпуск")
                .help("Путь к последнему выпуску и папка с файлами")
                .on_press(|s: &mut State| s.dialog = Some(super::dialogs::Sheet::Release))
                .build(k)
                .key("release"),
        );
    }
    group.child(el().grow(1.)).child(
        Button::new("О программе")
            .shortcut("F1")
            .on_press(|s: &mut State| s.dialog = Some(super::dialogs::Sheet::About))
            .build(k)
            .key("about"),
    )
}
