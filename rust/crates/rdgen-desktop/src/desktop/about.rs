//! Views/AboutWindow.axaml uses a white surface even when the editor is dark.
use crate::brand::Brand;
use apple_kit::{Button, Dialog, DialogMetrics, Kit, Link, LinkUnderline};
use rune::{Color, El, TextStyle, Tx, col, el, row, text};

const COMPANY: &str = "https://www.burservis.ru/niokr";
const OBSIDIAN: &str = "https://obsidian.md";

pub(crate) fn show<S: 'static>(
    brand: &Brand,
    light: &Kit,
    layer: &mut Vec<El>,
    dismiss: fn(&mut S, &mut Tx),
) {
    // Both the original artwork and the light theme are fixed for the window.
    layer.push(rune::memo("about-layer", (), || {
        panel(brand, light, dismiss)
    }));
}

fn panel<S: 'static>(brand: &Brand, light: &Kit, dismiss: fn(&mut S, &mut Tx)) -> El {
    let mut k = light.clone();
    k.metrics.dialog = Some(DialogMetrics {
        radius: k.radius.xl,
        padding: 10.,
        fill: Some(k.c.bg_base),
        border_width: 1.,
        border_color: Some(k.c.border_base),
        ..DialogMetrics::kit(light)
    });

    k.c.bg_button_neutral = Color::WHITE;
    let accent = k.c.text_accent;
    let muted = k.c.text_faint;
    let font = |size, weight| TextStyle::new(k.text_size(size), weight);
    let version = option_env!("RDGEN_PILOT_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
    let badge = row()
        .radius(12.)
        .fill(k.c.hover)
        .border(1., k.c.border_active)
        .px(10.)
        .py(4.)
        .child(
            text(format!("v{version}"))
                .font(font(12., 600.))
                .color(accent),
        );
    let author = row()
        .center_y()
        .gap(4.)
        .child(text("Автор:").font(font(13., 400.)).color(muted))
        .child(
            text("Семенишин Руслан")
                .font(font(13., 600.))
                .color(Color::srgb(0x111827)),
        );
    let company = Link::new(COMPANY)
        .href(COMPANY)
        .font(font(13., 400.))
        .color(accent)
        .underline(LinkUnderline::Always)
        .build(&k)
        .key("about-company");
    let obsidian = Link::new("Powered by Obsidian")
        .href(OBSIDIAN)
        .help("Obsidian — мощный инструмент для ведения заметок и базы знаний")
        .font(font(12., 400.))
        .color(muted)
        .leading(brand.obsidian())
        .build(&k)
        .gap(8.)
        .px(4.)
        .py(2.)
        .key("about-obsidian");
    let content = col()
        .items_center()
        .gap(12.)
        .child(brand.logo(200.).key("about-logo").help("Burservis"))
        .child(
            text("Генератор документации")
                .role("heading")
                .font(font(20., 700.))
                .color(k.c.bg_accent),
        )
        .child(badge)
        .child(author)
        .child(company)
        .child(el().w_full().h(1.).my(4.).fill(Color::srgb(0xE5E7EB)))
        .child(obsidian)
        .child(
            Button::new("ОК")
                .on_press(dismiss)
                .build(&k)
                .px(28.)
                .py(6.)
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
        .child(col().w_full().items_center().padding(24.).child(content))
        .build(&k, &mut layer);
    el().absolute(0., 0.).w_full().h_full().children(layer)
}
