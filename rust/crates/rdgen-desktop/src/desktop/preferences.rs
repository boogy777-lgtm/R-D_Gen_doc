//! Settings are an explicit user action. Keep editable values independent
//! of the document and only swap the running catalog after a successful save.
use super::{State, dialogs::Sheet};
use apple_kit::{self as ui, Button, Kit};
use document_io::{
    settings::Settings,
    templates::{self, TemplateInfo},
};
use rune::{El, FileDialogOptions, TextEdit, Tx, col, row, text};

type Result<T> = std::result::Result<T, String>;

#[derive(Default)]
pub(super) struct Preferences {
    pub(super) current: Settings,
    pub(super) profiles: Vec<TemplateInfo>,
    pub(super) loading: rune::Latest<Result<(Settings, Result<Vec<TemplateInfo>>)>>,
    pub(super) issue: Option<String>,
    author: TextEdit,
    factory: TextEdit,
    references: TextEdit,
}

impl State {
    pub(super) fn reload_config(&mut self) {
        self.config.loading.request((), |()| {
            Ok((
                document_io::settings::load()?,
                templates::list().map_err(|e| e.to_string()),
            ))
        });
    }

    pub(super) fn poll_config(&mut self) -> bool {
        let Some(result) = self.config.loading.take() else {
            return false;
        };
        match result {
            Ok((settings, profiles)) => {
                let root = settings.references.clone();
                if self.config.current.references != root || !self.references.watching() {
                    self.references.start(self.wake.clone(), root);
                }
                self.config.current = settings;
                self.config.issue = match profiles {
                    Ok(list) => {
                        self.config.profiles = list;
                        None
                    }
                    Err(e) => {
                        self.config.profiles.clear();
                        Some(format!("Проверьте папку шаблонов. {e}"))
                    }
                };
                if matches!(self.dialog, Some(Sheet::Preferences)) {
                    self.preferences();
                }
            }
            Err(error) => self.config.issue = Some(error),
        }
        true
    }

    pub(super) fn preferences(&mut self) {
        self.message = Ok(String::new());
        let current = &self.config.current;
        self.config.factory = TextEdit::new(&current.factory);
        self.config.references = TextEdit::new(&current.references);
        self.config.author = TextEdit::new(&current.author);
        self.dialog = Some(Sheet::Preferences);
    }

    fn apply_preferences(&mut self) {
        let mut settings = self.config.current.clone();
        settings.factory = self.config.factory.text.clone();
        settings.references = self.config.references.text.clone();
        settings.author = self.config.author.text.clone();
        self.save_config(settings);
    }
}

fn directory(s: &State, k: &Kit, factory: bool) -> El {
    let (label, key, buffer) = if factory {
        ("Папка шаблонов T_*.md", "factory", &s.config.factory)
    } else {
        (
            "Папка справочников Obsidian",
            "references",
            &s.config.references,
        )
    };
    let busy = s.config.loading.is_busy() || s.job.is_some();
    let control = ui::text_field(buffer, label)
        .read_only(busy)
        .on_edit(move |s: &mut State| {
            if factory {
                &mut s.config.factory
            } else {
                &mut s.config.references
            }
        })
        .build(k);
    let control = ui::input_frame(k, control, !busy)
        .key(key)
        .min_w(0.)
        .grow(1.);
    let choose = Button::new("Выбрать…")
        .disabled(busy)
        .help(label)
        .on_press(move |_: &mut State, tx: &mut Tx| {
            tx.open_folder(
                FileDialogOptions {
                    title: label.into(),
                    ..Default::default()
                },
                move |s: &mut State, result, _| match result {
                    Ok(Some(path)) => {
                        let field = if factory {
                            &mut s.config.factory
                        } else {
                            &mut s.config.references
                        };
                        *field = TextEdit::new(path.display().to_string());
                    }
                    Ok(None) => (),
                    Err(e) => s.config.issue = Some(format!("Введите путь вручную. {e}")),
                },
            );
        })
        .build(k)
        .key(format!("choose-{key}"));
    ui::field(
        k,
        label,
        None,
        row().w_full().gap(6.).child(control).child(choose),
    )
}

pub(super) fn page(s: &State, k: &Kit) -> (El, El) {
    let busy = s.config.loading.is_busy() || s.job.is_some();
    let label = "Автор новых редакций";
    let author = ui::text_field(&s.config.author, label)
        .read_only(busy)
        .on_edit(|s: &mut State| &mut s.config.author)
        .build(k);
    let hint = concat!(
        "Пути отсчитываются от рабочей папки. Внешние каталоги доступны только для чтения. ",
        "Настройки C# останутся без изменений."
    );
    let mut fields = col()
        .w_full()
        .gap(10.)
        .child(directory(s, k, true))
        .child(directory(s, k, false))
        .child(ui::field(
            k,
            label,
            None,
            ui::input_frame(k, author, !busy).key("default-author"),
        ))
        .child(
            text(hint)
                .color(k.c.text_muted)
                .font(k.ty.text_small)
                .wrap()
                .w_full(),
        );
    if busy {
        fields = fields.child(
            text(if s.job.is_some() {
                "Сохраняются настройки…"
            } else {
                "Обновляются каталоги…"
            })
            .role("status")
            .font(k.ty.text_small)
            .color(k.c.text_muted),
        );
    } else if let Some(error) = s.message.as_ref().err().or(s.config.issue.as_ref()) {
        fields = fields.child(
            text(error)
                .help_when_truncated(error)
                .role("alert")
                .color(k.c.danger.fg)
                .truncate_fade()
                .w_full(),
        );
    }
    let buttons = row()
        .gap(6.)
        .child(
            Button::new("Перечитать")
                .disabled(busy)
                .on_press(State::reload_config)
                .build(k)
                .key("reload-config"),
        )
        .child(
            Button::new("Применить")
                .variant(ui::ButtonVariant::Submit)
                .disabled(busy)
                .on_press(State::apply_preferences)
                .build(k)
                .key("apply-config"),
        );
    (fields, buttons)
}
