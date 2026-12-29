//! Bound Rune text shaping on the UI thread, not document length. Every byte
//! remains available for copying/export, even when a single line is enormous.
use super::State;
use apple_kit::{Button, Kit};
use rune::{El, TextEdit, Tx, row, text};
use std::ops::Range;

const PAGE: usize = 24 * 1024;

#[derive(Default)]
pub(super) struct Pages {
    source: String,
    ranges: Vec<Range<usize>>,
    index: usize,
}

fn split(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let mut end = text.floor_char_boundary((start + PAGE).min(text.len()));
        if end < text.len()
            && let Some(n) = text[start..end].rfind('\n')
        {
            end = start + n + 1;
        }
        ranges.push(start..end);
        start = end;
    }
    ranges
}

impl State {
    pub(super) fn set_preview(&mut self, text: String) {
        self.pages = Pages::default();
        if text.len() <= PAGE {
            self.preview = TextEdit::new(text);
        } else {
            self.pages.ranges = split(&text);
            self.pages.source = text;
            self.page(0);
        }
    }

    fn page(&mut self, index: usize) {
        if let Some(range) = self.pages.ranges.get(index) {
            self.pages.index = index;
            self.preview = TextEdit::new(&self.pages.source[range.clone()]);
        }
    }
}

pub(super) fn controls(s: &State, k: &Kit) -> El {
    let mut controls = row().w_full().gap(8.).center_y().child(
        text("Markdown текущей формы")
            .color(k.c.text_accent)
            .font(k.ty.body_medium)
            .grow(1.),
    );
    let pages = s.pages.ranges.len();
    let i = s.pages.index;
    if pages > 1 {
        controls = controls
            .child(
                text(format!("Часть {} из {pages}", i + 1))
                    .font(k.ty.text_small)
                    .color(k.c.text_muted),
            )
            .child(
                Button::new("Назад")
                    .disabled(i == 0)
                    .on_press(move |s: &mut State| s.page(i.saturating_sub(1)))
                    .build(k)
                    .key("prev-page"),
            )
            .child(
                Button::new("Далее")
                    .disabled(i + 1 >= pages)
                    .on_press(move |s: &mut State| s.page(i + 1))
                    .build(k)
                    .key("next-page"),
            );
    }
    controls.child(
        Button::new("Копировать всё")
            .disabled(s.preview.text.is_empty() || s.read.is_busy())
            .on_press(|s: &mut State, tx: &mut Tx| {
                let content = if s.pages.ranges.is_empty() {
                    &s.preview.text
                } else {
                    &s.pages.source
                };
                super::dialogs::copy(tx, content.clone());
            })
            .build(k)
            .key("copy-all"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_chunks_preserve_unicode_crlf_and_unbroken_lines() {
        let source = format!(
            "Заголовок\r\n{}\n{}",
            "😀Я".repeat(PAGE),
            "A\r\n".repeat(PAGE)
        );
        let ranges = split(&source);
        assert!(ranges.iter().all(|r| r.len() <= PAGE && !r.is_empty()));
        assert_eq!(
            ranges.into_iter().map(|r| &source[r]).collect::<String>(),
            source
        );
    }
}
