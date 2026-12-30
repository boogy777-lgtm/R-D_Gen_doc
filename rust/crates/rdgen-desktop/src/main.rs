//! Document editor. Keep the M1 in-memory gallery available for repeatable UI checks.
#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(feature = "tooling")), windows_subsystem = "windows")]

mod brand;
#[cfg(test)]
mod checksum;
mod desktop;
mod documents;
use document_io::workspace;

use apple_kit::{
    self as ui, Button, ButtonVariant, Checkbox, Dialog, Kit, Switch, Tree, TreeModel,
};
use documents::Documents;
use rune::{AppSpec, Cx, El, TextEdit, Tx, col, el, row, text};

const TABS: [&str; 4] = ["Документ", "Настройки", "База данных", "MD Preview"];

const SECTIONS: [(&str, &str, &str); 5] = [
    (
        "purpose",
        "1. Цель",
        "Проверить комплектность перед передачей документации.",
    ),
    (
        "scope",
        "2. Область применения",
        "Комплекты проектной документации.",
    ),
    ("terms", "3. Термины", "ЛРИ — лист регистрации изменений."),
    (
        "process",
        "4. Порядок проверки",
        "Проверить обозначения и редакции.",
    ),
    (
        "check",
        "4.1. Сверка",
        "Сверить состав комплекта с ведомостью.",
    ),
];

#[derive(PartialEq, Eq, Debug, Default)]
enum Popup {
    #[default]
    None,
    Clear,
    About,
}

struct Gallery {
    light: Kit,
    dark: Kit,
    override_dark: Option<bool>,
    brand: brand::Brand,
    tab: usize,
    popup: Popup,
    title: TextEdit,
    bodies: [TextEdit; 5],
    active: usize,
    sizes: ui::ComboboxState,
    preview: TextEdit,
    tree: TreeModel<usize>,
    documents: Documents,
    numbering: bool,
    rows: usize,
}

impl Default for Gallery {
    fn default() -> Self {
        let mut tree = TreeModel::new();
        for (i, (id, _, _)) in SECTIONS.iter().copied().enumerate() {
            if id == "process" {
                tree.insert_branch(None, id, i);
            } else {
                tree.insert((id == "check").then_some("process"), id, i);
            }
        }
        tree.expand_all();
        tree.select("purpose");
        let mut gallery = Self {
            light: ui::theme(false),
            dark: ui::theme(true),
            override_dark: None,
            brand: brand::Brand::default(),
            tab: 0,
            popup: Popup::None,
            title: TextEdit::new("Проверка комплекта документации"),
            bodies: SECTIONS.map(|(_, _, sample)| TextEdit::new(sample)),
            active: 0,
            sizes: ui::ComboboxState::default(),
            preview: TextEdit::default(),
            tree,
            documents: Documents::default(),
            numbering: true,
            rows: 6,
        };
        gallery.refresh();
        gallery
    }
}

impl Gallery {
    fn section_label(&self) -> &'static str {
        let heading = SECTIONS[self.active].1;
        if self.numbering {
            heading
        } else {
            heading.split_once(' ').map_or(heading, |(_, title)| title)
        }
    }

    fn body(&self) -> &TextEdit {
        &self.bodies[self.active]
    }

    // A single selected field exercises read-only rendering. M4 uses the shared codec.
    fn refresh(&mut self) {
        self.preview = TextEdit::new(format!(
            "# {}\n\n## {}\n\n{}",
            self.title.text,
            self.section_label(),
            self.body().text
        ));
    }

    fn set_tab(&mut self, tab: usize) {
        self.tab = tab;
        self.popup = Popup::None;
        self.documents.menu = None;
        self.sizes.close();
    }

    fn dismiss(&mut self, tx: &mut Tx) {
        self.popup = Popup::None;
        tx.focus("clear", true);
    }
}

fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--confirm-mcp")) {
        return rdgen_approval::run();
    }
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    if std::env::var_os("RDGEN_GALLERY").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return desktop::run();
    }
    gallery_app().run();
}

fn gallery_app() -> rune::App<Gallery> {
    rune::App::new(AppSpec::<Gallery> {
        scenes: &[
            ("form", |s| s.set_tab(0)),
            ("settings", |s| s.set_tab(1)),
            ("table", |s| s.set_tab(2)),
            ("preview", |s| s.set_tab(3)),
            ("error", |s| {
                s.title = TextEdit::default();
                s.refresh();
            }),
            ("dialog", |s| s.popup = Popup::Clear),
            ("about", |s| s.popup = Popup::About),
        ],
        ..AppSpec::new(
            "Генератор документации • Галерея",
            (900.0, 600.0),
            Gallery::default,
            view,
        )
    })
    .on_key_capture(|s, event, _| {
        if event.key != rune::Key::Function(1)
            || s.popup != Popup::None
            || event.mods.alt
            || event.mods.shift
        {
            return false;
        }
        s.popup = Popup::About;
        true
    })
}

fn view(s: &Gallery, cx: &mut Cx<Gallery>) -> El {
    cx.press_on_return();
    let dark = s.override_dark.unwrap_or_else(|| cx.system_dark());
    let k = if dark { &s.dark } else { &s.light };
    let mut layer = vec![];
    if s.popup == Popup::About {
        desktop::about::show(&s.brand, k, &mut layer, |s: &mut Gallery, _| {
            s.popup = Popup::None;
        });
    }
    let about = Button::new("О программе")
        .on_press(|s: &mut Gallery| s.popup = Popup::About)
        .build(k)
        .key("about");
    let tools = ui::toolbar("Галерея")
        .child(s.brand.logo_tile(k, 160., "logo"))
        .child(
            text("Галерея компонентов")
                .font(k.ty.ui_medium)
                .color(k.c.text_muted),
        )
        .child(el().grow(1.0))
        .child(about)
        .child(
            Switch::new(dark)
                .label("Тёмная тема")
                .on_toggle(move |s: &mut Gallery| s.override_dark = Some(!dark))
                .build(k)
                .key("dark"),
        );
    let tabs = ui::tabs(k, &TABS, s.tab, "content", |s: &mut Gallery, i, _| {
        s.set_tab(i)
    })
    .key("tabs");
    let page = match s.tab {
        0 => form(s, k, &mut layer),
        1 => settings(s, k, &mut layer),
        2 => documents::view(s, k, &mut layer),
        _ => ui::panel(k)
            .child(
                text("Образец Markdown")
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base),
            )
            .child(
                ui::input_frame(
                    k,
                    ui::text_editor(&s.preview, "Предпросмотр")
                        .rows(14)
                        .read_only(true)
                        .on_edit(|s: &mut Gallery| &mut s.preview)
                        .build(k),
                    false,
                )
                .key("preview"),
            ),
    };
    let body = col()
        .w_full()
        .h_full()
        .gap(16.0)
        .padding(20.0)
        .fill(k.c.page)
        .child(tools)
        .child(tabs)
        .child(
            col()
                .key("content")
                .w_full()
                .role("tabpanel")
                .label(TABS[s.tab])
                .grow(1.0)
                .min_h(0.0)
                .child(
                    page.key(format!("page-{}", s.tab))
                        .w_full()
                        .grow(1.)
                        .min_h(0.),
                ),
        )
        .child(
            text("Демонстрационные данные   ·   Изменения хранятся только в этом окне")
                .font(k.ty.text_small)
                .color(k.c.text_muted),
        );
    ui::root(body, layer)
}

fn form(s: &Gallery, k: &Kit, layer: &mut Vec<El>) -> El {
    let actions = row()
        .w_full()
        .padding(16.0)
        .gap(8.0)
        .justify_end()
        .child(
            Button::new("Отмена")
                .variant(ButtonVariant::Ghost)
                .build(k)
                .on_press(Gallery::dismiss)
                .key("cancel"),
        )
        .child(
            Button::new("Очистить")
                .variant(ButtonVariant::Danger)
                .build(k)
                .on_press(|s: &mut Gallery, tx: &mut Tx| {
                    s.bodies[s.active] = TextEdit::default();
                    s.refresh();
                    s.popup = Popup::None;
                    tx.focus("body", true);
                })
                .key("confirm"),
        );
    Dialog::new(
        "confirm-clear",
        format!("Очистить поле «{}»?", s.section_label()),
    )
    .description("Текст примера будет удалён.")
    .fit()
    .width(390.0)
    .close_label("Закрыть")
    .open(s.popup == Popup::Clear)
    .on_close_tx(Gallery::dismiss)
    .child(actions)
    .build(k, layer);
    let nav = Tree::new(
        |s: &Gallery| &s.tree,
        |s: &mut Gallery| &mut s.tree,
        |i| SECTIONS[*i].1,
    )
    .name("Разделы")
    .on_select(|s: &mut Gallery, id, _| {
        if let Some(i) = s.tree.get(id) {
            s.active = *i;
            s.refresh();
        }
    })
    .scroll_bar(true)
    .build(s, k)
    .grow(1.0)
    .min_h(0.0);
    let sidebar = ui::panel(k)
        .w(245.0)
        .child(text("Разделы").font(k.ty.ui_medium).color(k.c.text_muted))
        .child(nav);
    let blank = s.title.text.trim().is_empty();
    let title = ui::text_field(&s.title, "Название")
        .invalid(blank)
        .placeholder("Название документа")
        .on_edit(|s: &mut Gallery| &mut s.title)
        .on_change(|s: &mut Gallery, _| s.refresh())
        .build(k);
    let title = ui::input_frame(k, title, !blank).key("title");
    let body = ui::text_editor(s.body(), s.section_label())
        .rows(s.rows)
        .placeholder("Введите текст раздела")
        .on_edit(|s: &mut Gallery| &mut s.bodies[s.active])
        .on_change(|s: &mut Gallery, _| s.refresh())
        .build(k);
    let body = ui::input_frame(k, body, true).key("body");
    let fields = col()
        .w_full()
        .gap(20.0)
        .padding(2.0)
        .child(ui::field(
            k,
            "Название",
            blank.then_some("Укажите название."),
            title,
        ))
        .child(ui::field(k, s.section_label(), None, body));
    let buttons = row()
        .w_full()
        .gap(12.0)
        .justify_end()
        .child(
            Button::new("Очистить поле")
                .disabled(s.body().text.is_empty())
                .on_press(|s: &mut Gallery| s.popup = Popup::Clear)
                .build(k)
                .key("clear"),
        )
        .child(
            Button::new("Предпросмотр")
                .variant(ButtonVariant::Submit)
                .disabled(blank)
                .on_press(|s: &mut Gallery| s.set_tab(3))
                .build(k)
                .key("show-preview"),
        );
    row().w_full().gap(16.0).child(sidebar).child(
        ui::panel(k)
            .grow(1.0)
            .min_w(0.0)
            .child(ui::scroll_view(k, fields).key("fields"))
            .child(buttons),
    )
}

fn settings(s: &Gallery, k: &Kit, layer: &mut Vec<El>) -> El {
    let options = ["3", "6", "12"].map(|v| ui::ComboboxOption::new(v, v));
    let size = ui::Combobox::new("line-count", &s.sizes, &options, |s: &mut Gallery| {
        &mut s.sizes
    })
    .label("Число строк")
    .current(Some(&s.rows.to_string()))
    .search_label("Найти число строк")
    .search_placeholder("Поиск")
    .empty_message("Нет совпадений")
    .on_choose(|s, value, _| {
        if let Ok(rows) = value.parse() {
            s.rows = rows;
        }
    })
    .build(k, layer);
    let mut states = row()
        .gap(10.0)
        .center_y()
        .role("list")
        .label("Состояния кнопок");
    for (name, state) in [
        ("Обычное", ui::State::Rest),
        ("Наведение", ui::State::Hover),
        ("Нажатие", ui::State::Pressed),
        ("Фокус", ui::State::Focus),
        ("Недоступно", ui::State::Disabled),
    ] {
        states = states.child(Button::new(name).state(state).build(k).inert().key(name));
    }
    ui::panel(k)
        .child(ui::field(k, "Число строк в редакторе раздела", None, size))
        .child(
            Checkbox::new(s.numbering)
                .label("Показать номер раздела в образце Markdown")
                .on_toggle(|s: &mut Gallery| {
                    s.numbering = !s.numbering;
                    s.refresh();
                })
                .build(k)
                .key("numbering"),
        )
        .child(
            text("Образцы состояний кнопки")
                .font(k.ty.ui_medium)
                .color(k.c.text_muted),
        )
        .child(states)
}

#[cfg(test)]
mod tests;
