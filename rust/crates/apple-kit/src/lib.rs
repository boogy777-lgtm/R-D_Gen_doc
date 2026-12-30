//! Shared Rune controls for the document editor and approval window.
#![forbid(unsafe_code)]

use rune::{Color, El, ScrollSpec, TextEdit, col, row};
pub use rune_headless::root;
pub use rune_kit_core::{
    Badge, BadgeVariant, Button, ButtonVariant, Cell, Checkbox, Combobox, ComboboxOption,
    ComboboxState, Dialog, DialogMetrics, Field, IconButton, IconButtonVariant, Kit, Link,
    LinkUnderline, MenuItem, Popover, SegmentedControl, Select, SelectOption, SortDir, State,
    Switch, Table, TableColumn, TableState, TextArea, TextInput, Tree, TreeModel, context_menu,
    glyphs,
};
use rune_kit_core::{ScrollBar, TreeStyle};

mod tabs;
mod theme;
pub use tabs::tabs;
pub use theme::theme;

pub fn panel(k: &Kit) -> El {
    col()
        .fill(k.c.bg_base)
        .border(1., k.c.border_base)
        .radius(k.radius.lg)
        .padding(14.)
        .gap(12.0)
}

/// Keep active rows and the latest revision in view at the minimum window height.
pub fn form_panel(k: &Kit) -> El {
    panel(k).py(10.).gap(9.)
}

pub fn outline_style(k: &Kit) -> TreeStyle {
    let mut style = TreeStyle::from_kit(k).label(k.ty.ui, k.c.text_base, k.c.info.fg);
    style.selected = k.c.info.bg;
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

pub fn field(k: &Kit, label: &str, error: Option<&str>, control: El) -> El {
    Field::new()
        .label(label)
        .error_opt(error)
        .control(control)
        .build(k)
        .gap(4.)
}

/// Replace Rune's full-surface hover wash with a paint-only edge. Native
/// focus and invalid outlines retain priority, including during text selection.
pub fn input_frame(k: &Kit, control: El, hover_enabled: bool) -> El {
    if k.forced.is_some() {
        return control;
    }
    let control = control
        .hover(Color::TRANSPARENT)
        .border(1., k.c.border_strong);
    if hover_enabled {
        control.hover_border(k.c.border_hover).focus_within_flat()
    } else {
        control
    }
}

pub fn text_field(value: &TextEdit, name: &str) -> TextInput {
    TextInput::new(value)
        .selection_color(theme::selection())
        .label(name)
        .large()
        .width(None)
}

/// An unsized inline Select uses Rune's compact 24 pt trigger instead of the
/// theme's regular button height, which matches our single-line text fields.
pub fn field_select(
    key: impl Into<String>,
    options: impl IntoIterator<Item = impl Into<SelectOption>>,
) -> Select {
    Select::options(key, options).control_size(rune_kit_core::ControlSize::Regular)
}

pub fn search_field(k: &Kit, value: &TextEdit, name: &str) -> TextInput {
    text_field(value, name)
        .placeholder(name)
        .leading_icon(k.glyph.search)
        .clear_button()
}

pub fn text_editor(value: &TextEdit, name: &str) -> TextArea {
    TextArea::new(value)
        .selection_color(theme::selection())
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
                .font(k.ty.body_medium)
                .color(k.c.text_strong)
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
