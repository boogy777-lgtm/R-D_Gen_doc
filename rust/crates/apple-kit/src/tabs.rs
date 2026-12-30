use rune::{El, Tx};
use rune_kit_core::{Kit, SegmentedControl};

/// The segmented control owns the indicator, roving focus and tab semantics.
pub fn tabs<S: 'static>(
    k: &Kit,
    labels: &[&str],
    active: usize,
    panel_key: &'static str,
    on_pick: impl Fn(&mut S, usize, &mut Tx) + Clone + 'static,
) -> El {
    let mut bar = SegmentedControl::new(labels, Some(active))
        .as_tabs()
        .label("Режим работы")
        .key("tabs")
        .width(Some(k.text_size(112.) * labels.len() as f32))
        .on_pick(on_pick);
    for i in 0..labels.len() {
        bar = bar
            .segment_key(i, format!("segment{i}"))
            .controls(i, panel_key);
    }
    bar.build(k)
}
