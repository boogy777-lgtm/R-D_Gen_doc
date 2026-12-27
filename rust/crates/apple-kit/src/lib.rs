//! Reusable Rune controls for the editor. Geometry is provisional until the
//! independent UIKit capture set has been approved.
#![forbid(unsafe_code)]

use rune::{El, ScrollSpec, TextEdit, Tx, col, color::hex, row};
pub use rune_headless::root;
pub use rune_kit_core::{
    Button, ButtonVariant, Cell, Checkbox, Combobox, ComboboxOption, ComboboxState, Dialog, Field,
    Kit, MenuItem, Popover, SegmentedControl, Select, SelectOption, SortDir, State, Switch, Table,
    TableColumn, TableState, TextArea, TextInput, Tree, TreeModel, context_menu,
};
use rune_kit_core::{ButtonMetrics, PaletteSeed, Radius, ScrollBar, SwitchLook, TreeStyle};

/// Build once per appearance. Rune derives hover, press, disabled, and focus colors.
pub fn theme(dark: bool) -> Kit {
    let (page, ink, accent) = if dark {
        ("#1C1C1E", "#F5F5F7", "#409CFF")
    } else {
        ("#FFFFFF", "#1C1C1E", "#0066CC")
    };
    let mut kit = Kit::from_palette(PaletteSeed {
        bg: hex(page).expect("page color"),
        fg: hex(ink).expect("text color"),
        accent: hex(accent).expect("accent color"),
    });
    kit.c.page = hex(if dark { "#101012" } else { "#F2F2F7" }).expect("page color");
    // Keep active labels and hints legible on both the panel and page.
    kit.c.text_muted = hex(if dark { "#C6C6CA" } else { "#535359" }).expect("secondary text");
    kit.c.text_faint = hex(if dark { "#B6B6BA" } else { "#626268" }).expect("hint text");
    kit.radius = Radius {
        xs: 4.0,
        sm: 7.0,
        md: 10.0,
        lg: 14.0,
        xl: 18.0,
    };
    kit.metrics.switch_look = Some(SwitchLook::flat(&kit));
    let mut buttons = ButtonMetrics::kit(&kit);
    buttons.regular.height = 32.0;
    buttons.regular.padding_x = 15.0;
    buttons.large.height = 36.0;
    buttons.extra_large.height = 44.0;
    kit.metrics.button = Some(buttons);
    kit
}

pub fn panel(k: &Kit) -> El {
    col()
        .fill(k.c.bg_base)
        .radius(k.radius.lg)
        .padding(18.0)
        .gap(12.0)
}

/// Keep active rows and the latest revision in view at the minimum window height.
pub fn form_panel(k: &Kit) -> El {
    panel(k).py(10.).gap(9.)
}

pub fn outline_style(k: &Kit) -> TreeStyle {
    let mut style = TreeStyle::from_kit(k);
    style.row_height = k.text_size(23.);
    style
}

pub fn toolbar(name: &str) -> El {
    row()
        .role("toolbar")
        .label(name)
        .w_full()
        .center_y()
        .gap(12.0)
}

pub fn scroll_view(k: &Kit, content: El) -> El {
    col()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(content)
        .scroll_bar(k)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
}

pub fn tabs<S: 'static>(
    k: &Kit,
    labels: &[&str],
    active: usize,
    panel_key: &'static str,
    on_pick: impl Fn(&mut S, usize, &mut Tx) + Clone + 'static,
) -> El {
    let mut strip = SegmentedControl::new(labels, Some(active))
        .as_tabs()
        .width(None);
    for i in 0..labels.len() {
        strip = strip.controls(i, panel_key);
    }
    strip.on_pick(on_pick).build(k)
}

pub fn field(k: &Kit, label: &str, error: Option<&str>, control: El) -> El {
    Field::new()
        .label(label)
        .error_opt(error)
        .control(control)
        .build(k)
}

pub fn text_field(value: &TextEdit, name: &str) -> TextInput {
    TextInput::new(value).label(name).large().width(None)
}

pub fn search_field(k: &Kit, value: &TextEdit, name: &str) -> TextInput {
    text_field(value, name)
        .placeholder(name)
        .leading_icon(k.glyph.search)
        .clear_button()
}

pub fn text_editor(value: &TextEdit, name: &str) -> TextArea {
    TextArea::new(value)
        .label(name)
        .width(None)
        .rows(6)
        .scroll_bar(true)
        .return_inserts_newline(true)
}

/// Shared secondary heading with one-line context for grouped preferences.
/// Body text wraps at the viewport edge so larger platform text stays visible.
pub fn group_heading(k: &Kit, title: &str, description: &str) -> El {
    col()
        .w_full()
        .gap(4.)
        .child(
            rune::text(title)
                .role("heading")
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .wrap()
                .w_full(),
        )
        .child(
            rune::text(description)
                .font(k.ty.text_small)
                .color(k.c.text_muted)
                .wrap()
                .w_full(),
        )
}
