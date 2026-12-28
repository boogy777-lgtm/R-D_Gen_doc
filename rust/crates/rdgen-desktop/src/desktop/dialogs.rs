//! Keyboard commands are scoped to this window. Leave text editing, undo,
//! selection, composition and modal focus trapping to Rune.
use super::State;
use apple_kit::{Button, ButtonVariant, Dialog, Kit};
use rune::{El, Key, KeyEvent, Tx, col, row, text};

#[derive(Clone, Copy)]
pub(super) enum Sheet {
    About,
    File,
    Preferences,
    Templates,
    Revision,
    Release,
}

pub(super) fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.startup.is_some()
        || s.pending.is_some()
        || s.dialog.is_some()
        || s.files.menu.is_some()
        || s.references.open.is_some()
        || event.mods.alt
        || event.mods.shift
    {
        return false;
    }
    match event.key {
        Key::Command('s') if s.tab != 2 => s.save(),
        Key::Command('e') if s.tab != 2 => s.export(None),
        Key::Command(c @ '1'..='4') => {
            s.set_tab((c as u8 - b'1') as usize);
            tx.focus("tabs", true);
        }
        Key::Command('o' | 'n' | 'f') => {
            if s.tab != 2 {
                s.set_tab(2);
            }
            tx.focus(
                if event.key == Key::Command('n') {
                    "new-id"
                } else {
                    "find"
                },
                true,
            );
        }
        Key::Function(1) => s.dialog = Some(Sheet::About),
        Key::Function(5) if s.tab == 2 || s.tab == 3 => {
            s.preview_revision = None;
            s.set_tab(s.tab);
        }
        Key::Command('c') if s.tab == 2 && tx.focus_within("saved") && !tx.text_focused() => {
            s.copy_selected(tx)
        }
        Key::Delete if s.tab == 2 && tx.focus_within("saved") && !tx.text_focused() => {
            s.trash_selected(tx)
        }
        _ => return false,
    }
    true
}

pub(super) fn copy(tx: &mut Tx, text: String) {
    tx.copy_then(text, |s: &mut State, result, _| {
        if let Err(rune::CopyError::Failed(_)) = result {
            s.message =
                Err("Буфер обмена недоступен. Освободите его и повторите копирование.".into());
        }
    });
}

fn dismiss(s: &mut State, tx: &mut Tx) {
    let back = match s.dialog {
        Some(Sheet::About) => "about",
        Some(Sheet::File) => "file",
        Some(Sheet::Templates) => "new-id",
        Some(Sheet::Revision) => "field-number",
        Some(Sheet::Preferences) => "preferences",
        _ => "release",
    };
    s.dialog = None;
    tx.focus(back, true);
}

fn link(k: &Kit, label: &str, url: &'static str) -> El {
    Button::new(label)
        .variant(ButtonVariant::Ghost)
        .help(url)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            let failed = move |s: &mut State, tx: &mut Tx| {
                s.message = Err(format!("Откройте ссылку в браузере · {url}"));
                if matches!(s.dialog, Some(Sheet::About)) {
                    dismiss(s, tx);
                }
            };
            if tx
                .open_url_then(url, move |s: &mut State, outcome, tx| {
                    if outcome.is_err() {
                        failed(s, tx);
                    }
                })
                .is_err()
            {
                failed(s, tx);
            }
        })
        .build(k)
}

fn show_folder(s: &mut State, tx: &mut Tx) {
    let Some(path) = &s.release else { return };
    let folder = std::env::current_dir()
        .ok()
        .map(|root| root.join(path))
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf));
    let binary = if cfg!(windows) {
        std::env::var_os("SystemRoot")
            .map(|root| std::path::PathBuf::from(root).join("explorer.exe"))
    } else if cfg!(target_os = "macos") {
        Some("/usr/bin/open".into())
    } else {
        Some("xdg-open".into())
    };
    let child = binary
        .zip(folder)
        .and_then(|(command, dir)| std::process::Command::new(command).arg(dir).spawn().ok());
    if let Some(mut child) = child {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    } else {
        s.message = Err(format!(
            "Папка не открылась. Скопируйте путь к файлу · {path}"
        ));
    }
    dismiss(s, tx);
}

pub(super) fn show(s: &State, k: &Kit, layer: &mut Vec<El>) {
    if s.pending.is_some() {
        return;
    }
    let Some(sheet) = s.dialog else { return };
    let (title, details, actions) = match sheet {
        Sheet::Templates => ("Новый документ", super::files::templates_page(s, k), row()),
        Sheet::Revision => {
            let page = col().w_full().child(text(format!("Добавить в ЛРИ редакцию {} от {}? Номер и дата в реквизитах изменятся вместе. Предыдущие строки сохранятся.",
                s.inputs["number"].text, s.inputs["date"].text)).font(k.ty.ui_medium).color(k.c.text_base).wrap().w_full());
            let actions = row().child(
                Button::new("Добавить запись")
                    .variant(ButtonVariant::Submit)
                    .on_press(|s: &mut State| {
                        s.dialog = None;
                        s.append(true);
                    })
                    .build(k)
                    .key("confirm-register"),
            );
            ("Новая редакция", page, actions)
        }
        Sheet::Preferences => {
            let (page, buttons) = super::preferences::page(s, k);
            ("Настройки приложения", page, buttons)
        }
        Sheet::File => ("Файл", super::picker::page(k), row()),
        Sheet::About => {
            let details = col()
                .w_full()
                .gap(14.)
                .child(
                    row()
                        .center_y()
                        .gap(14.)
                        .child(s.brand.mark())
                        .child(s.brand.logo(200.)),
                )
                .child(
                    text(format!(
                        "R-D Gen Doc  {}   ·   Rust + Rune",
                        option_env!("RDGEN_PILOT_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
                    ))
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base),
                )
                .child(
                    text("Семенишин Руслан · НИОКР БурСервис")
                        .font(k.ty.text_small)
                        .color(k.c.text_muted),
                )
                .child(
                    text(concat!(
                        "Ctrl+1…4 — вкладки   ·   Ctrl+O — поиск   ·   Ctrl+N — создание\n",
                        "Ctrl+S — сохранить   ·   Ctrl+E — выпуск Word   ·   F5 — обновить\n",
                        "В списке документов Ctrl+C копирует код, Shift+F10 открывает меню."
                    ))
                    .font(k.ty.text_small)
                    .color(k.c.text_muted)
                    .wrap()
                    .w_full(),
                );
            let actions = row()
                .gap(8.)
                .child(link(k, "НИОКР БурСервис", "https://www.burservis.ru/niokr"))
                .child(link(k, "Obsidian", "https://obsidian.md"));
            ("Генератор документации", details, actions)
        }
        Sheet::Release => {
            let Some(path) = &s.release else { return };
            let details = col()
                .gap(10.)
                .w_full()
                .child(
                    text(if std::path::Path::new(path).is_absolute() {
                        "Копия сохранена. Относительные ссылки Markdown требуют файлов рядом с копией."
                    } else { "Word, Markdown и манифест сохранены в одной папке." })
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .wrap()
                        .w_full(),
                )
                .child(
                    text(path)
                        .font(k.ty.text_small)
                        .color(k.c.text_muted)
                        .wrap()
                        .w_full(),
                );
            let actions = row()
                .gap(8.)
                .child(
                    Button::new("Копировать путь")
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            if let Some(path) = &s.release
                                && let Ok(root) = std::env::current_dir()
                            {
                                copy(tx, root.join(path).to_string_lossy().into_owned());
                            }
                        })
                        .build(k)
                        .key("copy-release"),
                )
                .child(
                    Button::new("Открыть папку")
                        .on_press(show_folder)
                        .build(k)
                        .key("folder"),
                );
            ("Выпуск готов", details, actions)
        }
    };
    Dialog::new("sheet", title)
        .fit()
        .width(530.)
        .close_label("Закрыть")
        .open(true)
        .on_close_tx(dismiss)
        .child(
            col().w_full().padding(16.).gap(20.).child(details).child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.)
                    .child(actions.grow(1.))
                    .child(
                        Button::new(if matches!(sheet, Sheet::Preferences) && s.job.is_some() {
                            "Скрыть"
                        } else if matches!(
                            sheet,
                            Sheet::Preferences | Sheet::Revision | Sheet::Templates
                        ) {
                            "Отмена"
                        } else {
                            "Готово"
                        })
                        .variant(
                            if matches!(
                                sheet,
                                Sheet::Preferences | Sheet::Revision | Sheet::Templates
                            ) {
                                ButtonVariant::Neutral
                            } else {
                                ButtonVariant::Submit
                            },
                        )
                        .on_press(dismiss)
                        .build(k)
                        .key("sheet-ok"),
                    ),
            ),
        )
        .build(k, layer);
}
