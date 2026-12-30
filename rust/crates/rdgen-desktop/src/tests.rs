use super::*;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn runtime() -> Runtime<Gallery> {
    let mut rt = gallery_app().headless_runtime((900.0, 600.0), Env::new(false, 1.0));
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<Gallery>) {
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
}

fn press(rt: &mut Runtime<Gallery>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(rt);
}

fn click(rt: &mut Runtime<Gallery>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

#[test]
fn cyrillic_enter_and_read_only_preview() {
    let mut rt = runtime();
    click(&mut rt, "body");
    press(&mut rt, Key::Text("Новая цель".into()));
    press(&mut rt, Key::Enter);
    assert!(
        rt.state.body().text.contains("Новая цель\n"),
        "{:?}",
        rt.state.body().text
    );
    click(&mut rt, "show-preview");
    assert_eq!(rt.state.tab, 3);
    let sample = rt.state.preview.text.clone();
    assert!(sample.contains("Новая цель\n"));
    click(&mut rt, "preview");
    press(&mut rt, Key::Text("Запрещено".into()));
    assert_eq!(sample, rt.state.preview.text);
}

#[test]
fn escape_restores_focus_and_only_confirmation_clears_the_sample() {
    let mut rt = runtime();
    let before = rt.state.body().text.clone();
    click(&mut rt, "clear");
    assert_eq!(rt.state.popup, Popup::Clear);
    press(&mut rt, Key::Tab);
    assert_eq!(rt.state.popup, Popup::Clear);
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.popup, Popup::None);
    assert_eq!(rt.state.body().text, before);
    assert_eq!(
        rt.elements()
            .into_iter()
            .find(|e| e.focused)
            .and_then(|e| e.key)
            .as_deref(),
        Some("clear")
    );
    click(&mut rt, "clear");
    click(&mut rt, "confirm");
    assert!(rt.state.body().text.is_empty());
    assert_eq!(rt.state.popup, Popup::None);
    click(&mut rt, "clear");
    assert_eq!(rt.state.popup, Popup::None);
}

#[test]
fn tabs_retain_input_and_theme() {
    let mut rt = runtime();
    let title = rt.state.title.text.clone();
    click(&mut rt, "dark");
    assert_eq!(rt.state.override_dark, Some(true));
    rt.update(|_, tx| tx.focus("tabs", true));
    settle(&mut rt);
    for expected in [1, 2, 3, 0] {
        press(&mut rt, Key::Right);
        assert_eq!(rt.state.tab, expected);
    }
    assert_eq!(rt.state.title.text, title);
    assert_eq!(rt.state.override_dark, Some(true));
}

#[test]
fn form_and_five_column_table_are_mounted_across_the_capture_matrix() {
    for size in [(900.0, 600.0), (1200.0, 800.0)] {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for dark in [false, true] {
                let mut rt = Runtime::new(Gallery::default(), view, size, Env::new(dark, scale));
                settle(&mut rt);
                for key in ["logo", "body", "title", "clear", "show-preview"] {
                    let (x, y) = rt.find(key).expect(key);
                    assert!(
                        x > 0.0 && x < size.0 && y > 0.0 && y < size.1,
                        "{key} {x} {y}"
                    );
                }
                rt.update(|s, _| s.set_tab(2));
                settle(&mut rt);
                assert_eq!(
                    rt.elements()
                        .iter()
                        .filter(|el| el.role == "columnheader")
                        .count(),
                    5
                );
            }
        }
    }
}

#[test]
fn tree_keyboard_navigation_keeps_independent_edit_buffers() {
    let mut rt = runtime();
    let first = rt.state.body().text.clone();
    rt.focus_by_role("tree", "Разделы");
    settle(&mut rt);
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.active, 1);
    click(&mut rt, "body");
    press(&mut rt, Key::Text("АСУ ТП".into()));
    assert!(rt.state.preview.text.contains("АСУ ТП"));
    rt.focus_by_role("tree", "Разделы");
    settle(&mut rt);
    press(&mut rt, Key::Up);
    assert_eq!(rt.state.body().text, first);
    press(&mut rt, Key::Down);
    assert!(rt.state.body().text.contains("АСУ ТП"));
}

#[test]
fn blank_title_prevents_preview_action() {
    let mut rt = runtime();
    rt.update(|s, _| {
        s.title = TextEdit::default();
        s.refresh();
    });
    settle(&mut rt);
    click(&mut rt, "show-preview");
    assert_eq!(rt.state.tab, 0);
}

#[test]
fn select_replace_and_undo_rebuild_preview() {
    let mut rt = runtime();
    click(&mut rt, "title");
    let title = rt.state.title.text.clone();
    let shortcut = |rt: &mut Runtime<Gallery>, ch| {
        rt.key(KeyEvent {
            key: Key::Command(ch),
            mods: Mods {
                cmd: true,
                ..Default::default()
            },
        });
        settle(rt);
    };
    shortcut(&mut rt, 'a');
    assert_eq!(rt.state.title.selected(), title);
    press(&mut rt, Key::Text("Проверка".into()));
    assert_eq!(rt.state.title.text, "Проверка");
    shortcut(&mut rt, 'z');
    assert_eq!(rt.state.title.text, title);
    assert!(rt.state.preview.text.contains(&title));
}

#[test]
fn gallery_uses_the_same_about_dialog_in_dark_mode() {
    let mut rt = runtime();
    click(&mut rt, "dark");
    click(&mut rt, "about");
    assert_eq!(rt.state.popup, Popup::About);
    let elements = rt.elements();
    let dialog = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("sheet-dialog"))
        .unwrap();
    assert_eq!(dialog.fill, rt.state.dark.c.bg_base);
    assert!(rt.find("about-logo").is_some());
    assert!(rt.find("about-obsidian").is_some());
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.popup, Popup::None);
    assert_eq!(rt.state.override_dark, Some(true));
}

#[test]
fn gallery_help_returns_to_the_active_editor() {
    let mut rt = runtime();
    click(&mut rt, "body");
    assert!(rt.state.body().focused);
    press(&mut rt, Key::Function(1));
    assert_eq!(rt.state.popup, Popup::About);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.focused && e.key.as_deref() == Some("sheet-ok"))
    );
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.popup, Popup::None);
    assert!(rt.state.body().focused);
}
