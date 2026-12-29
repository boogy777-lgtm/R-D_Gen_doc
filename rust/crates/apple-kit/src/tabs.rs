use rune::{El, Tx, el, row, text};
use rune_headless::{TabItem, Tabs};
use rune_kit_core::Kit;

/// Keep Rune's tab navigation and panel relationships, with the selected
/// underline and independent header states from App.axaml.
pub fn tabs<S: 'static>(
    k: &Kit,
    labels: &[&str],
    active: usize,
    panel_key: &'static str,
    on_pick: impl Fn(&mut S, usize, &mut Tx) + Clone + 'static,
) -> El {
    let mut strip = Tabs::new(panel_key)
        .tablist(row().key("tabs").w_full().h(32.))
        .selected(active)
        .on_select_tx(move |s: &mut S, i, _, tx| on_pick(s, i, tx));
    for (i, &label) in labels.iter().enumerate() {
        let selected = i == active;
        let key = format!("segment{i}");
        let mut tab = row()
            .key(key.as_str())
            .h_full()
            .shrink()
            .min_w(0.)
            .px(12.)
            .center()
            .hover_group_pointer()
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .press_color(k.c.contrast_pressed)
            .child(
                text(label)
                    .font(k.ty.body_medium)
                    .color(if selected {
                        k.c.text_accent
                    } else {
                        k.c.text_strong
                    })
                    .group_color(if selected || k.dark {
                        k.c.submit_hover
                    } else {
                        k.c.text_accent
                    })
                    .truncate()
                    .a11y_hidden(),
            );
        if selected {
            tab = tab.fill(k.c.hover).child(
                el().key("selected-pipe")
                    .pin(Some(12.), None, Some(12.), Some(0.))
                    .h(3.)
                    .radius(1.5)
                    .fill(k.c.bg_accent)
                    .a11y_hidden(),
            );
        }
        strip = strip.tab(
            TabItem::new(key, label)
                .controls(panel_key)
                .trigger(k.focus_ring(tab, 2., -2.)),
        );
    }
    strip.build_tablist()
}
