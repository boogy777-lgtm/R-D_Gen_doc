//! Rune owns the native dialogs. The callback only dispatches asynchronous work.
use super::{Action, State};
use apple_kit::{Button, Kit};
use rune::{El, FileDialogOptions, Tx, col, text};

fn open(s: &mut State, tx: &mut Tx) {
    s.dialog = None;
    let options = FileDialogOptions {
        title: "Открыть копию Markdown".into(),
        ..Default::default()
    }
    .filter("Markdown", &["md"]);
    tx.open_file(options, |s: &mut State, result, tx| match result {
        Ok(Some(path)) => s.request(Action::Import(path), tx),
        Ok(None) => (),
        Err(e) => {
            s.message = Err(format!(
                "Диалог недоступен. Поместите копию в docs и нажмите F5 в списке. {e}"
            ))
        }
    });
}

fn save(s: &mut State, tx: &mut Tx, word: bool) {
    s.dialog = None;
    if let Err(message) = s.ready() {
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
        file_name: Some(format!("{}.{ext}", s.workspace.document().doc_id())),
        ..Default::default()
    }
    .filter(label, &[ext]);
    tx.save_file(options, move |s: &mut State, result, _| match result {
        Ok(Some(_)) if generation != s.drafts.generation => {
            s.message = Err("Во время выбора пути форма изменилась. Повторите экспорт.".into())
        }
        Ok(Some(mut path)) => {
            if path.extension().is_none() {
                path.set_extension(ext);
            }
            s.export_copy(path, word);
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
        .child(text("Файл откроется как копия. Сохранение формы создаёт документ в docs. При экспорте укажите свободное имя.")
            .font(k.ty.text_small).color(k.c.text_muted).wrap().w_full())
        .child(Button::new("Новый из шаблона…").on_press(|s:&mut State| {
            s.set_tab(2);
            s.reload_config();
            s.dialog = Some(super::dialogs::Sheet::Templates);
        }).build(k).key("pick-template"))
        .child(Button::new("Открыть Markdown…").on_press(open).build(k).key("pick-md"))
        .child(Button::new("Экспорт Markdown…").on_press(|s: &mut State, tx: &mut Tx| save(s,tx,false)).build(k).key("copy-md"))
        .child(Button::new("Экспорт Word…").on_press(|s: &mut State, tx: &mut Tx| save(s,tx,true)).build(k).key("copy-docx"))
}
