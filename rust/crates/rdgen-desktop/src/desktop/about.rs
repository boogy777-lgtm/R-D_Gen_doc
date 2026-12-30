//! The editor and component gallery share one About dialog and the active Kit.
use crate::brand::Brand;
use apple_kit::{Badge, Button, Dialog, Kit, Link, LinkUnderline};
use rune::{El, TextStyle, Tx, col, el, row, text};

const COMPANY: &str = "https://www.burservis.ru/niokr";
const OBSIDIAN: &str = "https://obsidian.md";

pub(crate) fn show<S: 'static>(
    brand: &Brand,
    k: &Kit,
    layer: &mut Vec<El>,
    dismiss: fn(&mut S, &mut Tx),
) {
    layer.push(rune::memo("about-layer", k.dark, || {
        panel(brand, k, dismiss)
    }));
}

fn panel<S: 'static>(brand: &Brand, k: &Kit, dismiss: fn(&mut S, &mut Tx)) -> El {
    let accent = k.c.text_accent;
    let muted = k.c.text_faint;
    let font = |size, weight| TextStyle::new(k.text_size(size), weight);
    let version = option_env!("RDGEN_PILOT_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
    let badge = Badge::new(format!("v{version}"))
        .colors(k.c.info.bg, k.c.info.fg, None)
        .font(k.ty.ui_medium)
        .build(k);
    let author = row()
        .center_y()
        .gap(4.)
        .child(text("Автор:").font(font(13., 400.)).color(muted))
        .child(
            text("Семенишин Руслан")
                .font(font(13., 600.))
                .color(k.c.text_strong),
        );
    let company = Link::new(COMPANY)
        .href(COMPANY)
        .font(font(13., 400.))
        .color(accent)
        .underline(LinkUnderline::Always)
        .build(k)
        .key("about-company");
    let obsidian = Link::new("Powered by Obsidian")
        .href(OBSIDIAN)
        .help("Obsidian — мощный инструмент для ведения заметок и базы знаний")
        .font(font(12., 400.))
        .color(muted)
        .leading(brand.obsidian())
        .build(k)
        .gap(8.)
        .px(4.)
        .py(2.)
        .key("about-obsidian");
    let content = col()
        .items_center()
        .gap(12.)
        .child(brand.logo_tile(k, 200., "about-logo"))
        .child(
            text("Генератор документации")
                .role("heading")
                .font(font(20., 700.))
                .color(k.c.text_strong),
        )
        .child(badge)
        .child(author)
        .child(company)
        .child(el().w_full().h(1.).my(4.).fill(k.c.border_muted))
        .child(obsidian)
        .child(
            Button::new("ОК")
                .on_press(dismiss)
                .build(k)
                .w(88.)
                .default_button()
                .autofocus()
                .key("sheet-ok"),
        );
    let mut layer = Vec::with_capacity(2);
    Dialog::new("sheet", "О программе")
        .open(true)
        .width(420.)
        .fit()
        .close_label("Закрыть")
        .on_close_tx(dismiss)
        .body_scrollable(true)
        .child(col().w_full().items_center().px(24.).pb(24.).child(content))
        .build(k, &mut layer);
    el().absolute(0., 0.).w_full().h_full().children(layer)
}
