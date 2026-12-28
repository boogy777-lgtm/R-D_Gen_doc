//! Rune owns the native dialogs. The callback only dispatches asynchronous work.
use super::{Action, State};
use crate::workspace::Saved;
use apple_kit::{Button, Kit};
use rune::{El, FileDialogOptions, Tx, col, text};

pub(super) struct Import {
    pub(super) path: std::path::PathBuf,
    pub(super) with_images: bool,
}

fn open(s: &mut State, tx: &mut Tx, with_images: bool) {
    s.dialog = None;
    let options = FileDialogOptions {
        title: if with_images {
            "Скопировать Markdown и локальные изображения в docs".into()
        } else {
            "Открыть копию Markdown".into()
        },
        ..Default::default()
    }
    .filter("Markdown", &["md"]);
    tx.open_file(options, move |s: &mut State, result, tx| match result {
        Ok(Some(path)) => s.request(Action::Import(Import { path, with_images }), tx),
        Ok(None) => (),
        Err(e) => {
            s.message = Err(format!(
                "Диалог недоступен. Поместите копию в docs и нажмите F5 в списке. {e}"
            ))
        }
    });
}

pub(super) fn save(s: &mut State, tx: &mut Tx, word: bool, selected: Option<Saved>) {
    s.dialog = None;
    if selected.is_none()
        && let Err(message) = s.ready()
    {
        s.message = Err(message);
        return;
    }
    let generation = s.drafts.generation;
    let (label, ext) = if word {
        ("Word", "docx")
    } else {
        ("Markdown", "md")
    };
    let options = FileDialogOptions {
        title: format!("Экспорт копии · {label}"),
        file_name: Some(format!(
            "{}.{ext}",
            selected
                .as_ref()
                .map_or_else(|| s.workspace.document().doc_id(), |row| row.id.as_str())
        )),
        ..Default::default()
    }
    .filter(label, &[ext]);
    tx.save_file(options, move |s: &mut State, result, _| match result {
        Ok(Some(_)) if selected.is_none() && generation != s.drafts.generation => {
            s.message = Err("Во время выбора пути форма изменилась. Повторите экспорт.".into())
        }
        Ok(Some(mut path)) => {
            if path.extension().is_none() {
                path.set_extension(ext);
            }
            s.export_copy(path, word, selected);
        }
        Ok(None) => (),
        Err(e) => {
            s.message = Err(format!(
                "Диалог недоступен. Сохраните форму в docs или создайте выпуск в out. {e}"
            ))
        }
    });
}

pub(super) fn page(k: &Kit) -> El {
    col().gap(10.).w_full()
        .child(text("Открытие создаёт копию в памяти. Импорт сразу копирует Markdown и локальные PNG/JPEG в docs. Существующие файлы сохраняются.")
            .font(k.ty.text_small).color(k.c.text_muted).wrap().w_full())
        .child(Button::new("Новый из шаблона…").on_press(|s:&mut State| {
            s.set_tab(2);
            s.reload_config();
            s.dialog = Some(super::dialogs::Sheet::Templates);
        }).build(k).key("pick-template"))
        .child(Button::new("Открыть Markdown…").on_press(|s: &mut State, tx: &mut Tx| open(s,tx,false)).build(k).key("pick-md"))
        .child(Button::new("Импортировать с изображениями…").on_press(|s: &mut State, tx: &mut Tx| open(s,tx,true)).build(k).key("pick-bundle"))
        .child(Button::new("Экспорт Markdown…").on_press(|s: &mut State, tx: &mut Tx| save(s,tx,false,None)).build(k).key("copy-md"))
        .child(Button::new("Экспорт Word…").on_press(|s: &mut State, tx: &mut Tx| save(s,tx,true,None)).build(k).key("copy-docx"))
}
