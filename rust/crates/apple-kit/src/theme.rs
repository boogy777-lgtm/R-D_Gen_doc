//! Editor and approval windows share one palette and component geometry per appearance.
use rune::Color;
use rune_kit_core::{
    BadgeMetrics, ButtonMetrics, CheckboxColors, DialogMetrics, FieldMetrics, Kit, PaletteFocus,
    PaletteSeed, Radius, SegmentedLook, SegmentedMetrics, StateColors, SwitchLook, SwitchMetrics,
};

pub(super) fn selection() -> Color {
    Color::srgb(0x77A4E8).alpha(0.32)
}

pub fn theme(dark: bool) -> Kit {
    let pick = |light, night| Color::srgb(if dark { night } else { light });
    let accent = pick(0x3566AC, 0x9CC5FF);
    let mut k = Kit::from_palette_focus(
        PaletteSeed {
            bg: pick(0xFFFFFF, 0x252830),
            fg: pick(0x232938, 0xF1F4F9),
            accent,
        },
        PaletteFocus::Accent,
    );
    let c = &mut k.c;
    c.page = pick(0xF2F4F8, 0x181B22);
    c.layer_01 = pick(0xF8FAFD, 0x21252D);
    c.layer_02 = pick(0xE2E7EF, 0x323845);
    c.border_base = pick(0xDDE3EA, 0x414853);
    c.border_muted = pick(0xDFE4EC, 0x393F49);
    c.border_disabled = c.border_muted;
    c.text_muted = pick(0x505C6E, 0xC2CDDE);
    c.text_faint = pick(0x5D697F, 0xAEBACF);
    c.text_strong = pick(0x182132, 0xF4F7FF);
    c.text_accent = pick(0x2D548D, 0xACCEFF);
    c.scrim = pick(0x222C40, 0x060912).alpha(if dark { 0.62 } else { 0.32 });
    c.hover = pick(0xEAF0F8, 0x363F4D);
    c.pressed = pick(0xD7E3F3, 0x414E62);
    c.border_strong = pick(0x808B9E, 0x7E90A8);
    c.border_hover = pick(0x526E93, 0xA0B4CF);
    c.border_active = accent;

    // Status fills are quiet enough for long-lived badges and tree selection.
    let status = |bg, fg, border| StateColors {
        bg,
        fg,
        border,
        icon: fg,
    };
    c.info = status(
        pick(0xDBE9FF, 0x2D4565),
        pick(0x244D85, 0xC9E1FF),
        pick(0xBBD3F4, 0x466389),
    );
    c.success = status(
        pick(0xDAF1E8, 0x203E38),
        pick(0x205D49, 0xA7E5CB),
        pick(0xB6DECD, 0x395F55),
    );
    c.warning = status(
        pick(0xFBEBCB, 0x4B3C26),
        pick(0x79501C, 0xF7D394),
        pick(0xEED6A6, 0x705D40),
    );
    c.danger = status(
        pick(0xFDE7ED, 0x512F3A),
        pick(0xA12A46, 0xFFB4C7),
        pick(0xF3C7D2, 0x825163),
    );

    c.bg_button_neutral = pick(0xFFFFFF, 0x303641);
    c.bg_icon_button_contrast = pick(0xBCD6FF, 0xA7C9FA);
    c.submit_highlight = Color::TRANSPARENT;
    c.submit_hover = pick(0xA9CCFF, 0xBDDAFF);
    c.contrast_pressed = pick(0x96BAF4, 0x92B8ED);
    c.submit_fg = Color::srgb(0x102E53);
    c.submit_icon = c.submit_fg;
    c.layer_04 = pick(0x808BA1, 0x627085);
    c.knob = Color::WHITE;
    c.knob_on = pick(0xFFFFFF, 0x102E53);
    k.elevation.button_contrast.clear();
    // Rune's palette normally repaints every zero-blur ring with border_base.
    // Keep neutral buttons subtle and give fields their own full-pixel edge.
    k.ring = None;
    k.elevation.button_neutral.retain(|s| s.blur == 0.);
    for ring in &mut k.elevation.button_neutral {
        ring.color = c.border_base;
    }
    // A real border can change ink in-place. A second inset shadow would
    // double the line on hover and move the resting edge in by one point.
    k.elevation = k.elevation.with_input([]);

    k.radius = Radius {
        xs: 4.,
        sm: 6.,
        md: 8.,
        lg: 12.,
        xl: 16.,
    };
    k.metrics.field = Some(FieldMetrics {
        padding_x: 10.,
        focus_width: 2.,
        focus_offset: -2.,
        ..FieldMetrics::kit(&k)
    });
    k.metrics.text_area_min_height = Some(60.);
    k.metrics.dialog = Some(DialogMetrics {
        radius: k.radius.xl,
        fill: Some(k.c.bg_base),
        border_width: 1.,
        ..DialogMetrics::kit(&k)
    });
    k.metrics.badge = Some(BadgeMetrics {
        height: 22.,
        padding_x: 9.,
        radius: 11.,
        border_width: 0.,
    });
    k.metrics.segmented = Some(SegmentedMetrics {
        height: 34.,
        inset: 3.,
        gap: 2.,
        padding_x: 13.,
        radius: 10.,
    });
    k.metrics.segmented_look = Some(SegmentedLook {
        track_fill: k.c.layer_02,
        indicator_fill: pick(0xFFFFFF, 0x505C71),
        active_ink: k.c.text_strong,
        inactive_ink: k.c.text_muted,
        track_border_width: 0.,
        indicator_border_color: k.c.border_base,
        ..SegmentedLook::kit(&k)
    });
    k.metrics.checkbox = Some(CheckboxColors {
        fill: accent,
        border: accent,
        mark: pick(0xFFFFFF, 0x1A1A1A),
        unchecked_border: Some(k.c.text_strong),
        ..CheckboxColors::kit(&k)
    });
    let mut switches = SwitchMetrics::NS_SWITCH;
    switches.mini = SwitchMetrics {
        track_width: 36.,
        track_height: 21.,
        knob_width: 17.,
        knob_height: 17.,
        inset: 2.,
    };
    k.metrics.switch = Some(switches);
    k.metrics.switch_look = Some(SwitchLook::flat(&k));
    let mut buttons = ButtonMetrics::kit(&k);
    buttons.regular.height = 32.;
    buttons.regular.padding_x = 12.;
    buttons.large.height = 36.;
    buttons.extra_large.height = 44.;
    k.metrics.button = Some(buttons);
    k
}

#[test]
fn contrast_distinguishes_text_and_input_edges_from_decorative_lines() {
    fn ratio(a: Color, b: Color) -> f32 {
        let (a, b) = (a.luminance(), b.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    for dark in [false, true] {
        let k = theme(dark);
        let c = &k.c;
        for bg in [
            c.bg_icon_button_contrast,
            c.submit_hover,
            c.contrast_pressed,
        ] {
            assert!(ratio(c.submit_fg, bg) >= 4.5);
        }
        let tabs = k.metrics.segmented_look.unwrap();
        for (ink, bg) in [
            (tabs.active_ink, tabs.indicator_fill),
            (tabs.inactive_ink, tabs.track_fill),
            (c.text_accent, c.hover),
            (c.text_muted, c.page),
            (c.text_faint, c.bg_base),
            (c.danger.fg, c.bg_button_neutral),
        ] {
            assert!(ratio(ink, bg) >= 4.5, "{ink:?} on {bg:?}");
        }
        for state in [c.info, c.warning, c.success, c.danger] {
            assert!(ratio(state.fg, state.bg) >= 4.5);
        }
        assert!(ratio(c.border_hover, c.bg_base) >= 3.);
        assert!(ratio(c.border_focus, c.bg_base) >= 3.);
        assert!(ratio(c.danger.fg, c.bg_base) >= 3.);
        assert!(ratio(c.knob, c.layer_04) >= 3.);
        assert!(ratio(c.knob_on, c.bg_accent) >= 3.);
        assert!(k.elevation.input().is_empty());
        assert!(ratio(c.border_strong, c.bg_base) >= 3.);
        assert!(ratio(c.border_hover, c.bg_base) > ratio(c.border_strong, c.bg_base));
        assert_ne!(c.border_hover, c.border_focus);
        assert_ne!(c.border_strong, c.border_base);
    }
}
