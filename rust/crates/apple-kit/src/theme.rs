//! Burservis resources from App.axaml and the window/section borders in Views.
use rune::Color;
use rune_kit_core::{
    ButtonMetrics, CheckboxColors, DialogMetrics, Kit, PaletteFocus, PaletteSeed, Radius,
    SwitchLook,
};

const RED: u32 = 0xEA2C00;
const ORANGE: u32 = 0xFF4D1A;
const CORAL: u32 = 0xFF6E40;

/// Avalonia's SelectionBrush is #33EA2C00 (ARGB), independent of the window theme.
pub(super) fn selection() -> Color {
    Color::srgb(RED).alpha(0.2)
}

/// Build once per appearance. Rune's default focus colour is blue even with a custom seed.
pub fn theme(dark: bool) -> Kit {
    let pick = |light, night| Color::srgb(if dark { night } else { light });
    let accent = pick(RED, ORANGE);
    let mut k = Kit::from_palette_focus(
        PaletteSeed {
            bg: pick(0xFFFFFF, 0x202020),
            fg: pick(0x202020, 0xF5F5F5),
            accent,
        },
        PaletteFocus::Accent,
    );
    let c = &mut k.c;
    c.page = pick(0xFAFAFA, 0x1A1A1A);
    c.layer_01 = pick(0xF0F0F0, 0x292929);
    c.layer_02 = pick(0xE8E8E8, 0x242424);
    c.border_base = pick(0xD4D4D8, 0x494949);
    c.border_muted = pick(0xD0D0D0, 0x3A3A3A);
    c.border_disabled = pick(0xE0E0E0, 0x3A3A3A);
    c.text_muted = pick(0x555555, 0xD4D4D8);
    c.text_faint = pick(0x6B7280, 0xB6B6BA);
    c.text_strong = pick(0x7C1800, 0xFFB59A);
    c.scrim = Color::BLACK.alpha(0.5);

    // Submit reads bg_icon_button_contrast and overlays its state colours on top.
    c.bg_icon_button_contrast = accent;
    c.submit_highlight = Color::TRANSPARENT;
    c.submit_hover = pick(0xCC2400, CORAL);
    c.contrast_pressed = pick(0xA31D00, RED);
    c.submit_fg = Color::WHITE;
    c.submit_icon = Color::WHITE;
    c.knob_on = Color::WHITE;
    c.hover = if dark {
        accent.alpha(0.2)
    } else {
        Color::srgb(0xFFF0EB)
    };
    c.pressed = if dark {
        accent.alpha(0.4)
    } else {
        Color::srgb(0xFFD4C2)
    };
    c.border_active = pick(CORAL, ORANGE);
    k.elevation.button_contrast.clear();
    k.elevation.button_neutral.retain(|s| s.blur == 0.);

    k.radius = Radius {
        xs: 2.,
        sm: 3.,
        md: 4.,
        lg: 6.,
        xl: 8.,
    };
    k.metrics.dialog = Some(DialogMetrics {
        radius: k.radius.lg,
        fill: Some(k.c.bg_base),
        border_width: 1.,
        ..DialogMetrics::kit(&k)
    });
    k.metrics.checkbox = Some(CheckboxColors {
        fill: accent,
        border: accent,
        mark: pick(0xFFFFFF, 0x1A1A1A),
        unchecked_border: Some(k.c.text_strong),
        ..CheckboxColors::kit(&k)
    });
    k.metrics.switch_look = Some(SwitchLook {
        track_border: 1.,
        ..SwitchLook::flat(&k)
    });
    let mut buttons = ButtonMetrics::kit(&k);
    buttons.regular.height = 32.;
    buttons.regular.padding_x = 12.;
    buttons.large.height = 36.;
    buttons.extra_large.height = 44.;
    k.metrics.button = Some(buttons);
    k
}
