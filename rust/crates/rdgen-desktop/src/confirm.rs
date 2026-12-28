//! Single-purpose native approval. Never starts the editor or bootstrap.
//! Closing this window, losing its pipe or failing to render denies the write.
use apple_kit::{self as ui, Button, ButtonVariant};
use rune::{AppSpec, Cx, El, Tx, col, row, text};
use serde_json::Value;
use std::io::{Read, Write};

#[derive(Default)]
struct Decision {
    data: Value,
    accepted: bool,
}

fn visible(value: &Value) -> String {
    // Keep quotes and control escapes so untrusted paragraphs cannot replace
    // the field captions or reverse the apparent direction of a path.
    let mut rendered = String::new();
    for ch in value.to_string().chars() {
        match ch {
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' => {
                rendered.extend(ch.escape_unicode())
            }
            _ => rendered.push(ch),
        }
    }
    rendered
}

fn view(s: &Decision, cx: &mut Cx<Decision>) -> El {
    let k = &ui::theme(cx.system_dark());
    let d = &s.data;
    let action = if d["mode"] == "release" {
        "Выпустить MD и DOCX"
    } else {
        "Сохранить черновик"
    };
    let mut details = col().w_full().gap(12.);
    details = details
        .child(ui::group_heading(
            k,
            "Рабочая папка",
            &visible(&d["workspace"]),
        ))
        .child(ui::group_heading(
            k,
            "Версия источника",
            &visible(&d["version"]),
        ));
    if let Some(files) = d["files"].as_object() {
        for file in files.values() {
            details = details.child(ui::group_heading(
                k,
                &visible(&file["path"]),
                &format!("SHA-256  {}", visible(&file["sha256"])),
            ));
        }
    }
    if let Some(diff) = d["diff"].as_array() {
        for change in diff {
            details = details.child(
                ui::panel(k)
                    .w_full()
                    .child(
                        text(visible(&change["id"]))
                            .color(k.c.text_accent)
                            .font(k.ty.ui_medium),
                    )
                    .child(ui::group_heading(k, "Было", &visible(&change["before"])))
                    .child(ui::group_heading(k, "Станет", &visible(&change["after"]))),
            );
        }
    }
    col()
        .fill(k.c.page)
        .w_full()
        .h_full()
        .padding(20.)
        .gap(14.)
        .child(ui::group_heading(
            k,
            &format!("{action} · {}", visible(&d["document"])),
            "Запрос из MCP Apps. Проверьте папку, файлы и правки. Закрытие окна отменит операцию.",
        ))
        .child(ui::scroll_view(k, details).key("approval-diff"))
        .child(
            row()
                .gap(12.)
                .child(
                    Button::new("Отмена")
                        .on_press(|_: &mut Decision, tx: &mut Tx| tx.quit())
                        .build(k)
                        .key("decline"),
                )
                .child(
                    Button::new(action)
                        .variant(ButtonVariant::Submit)
                        .on_press(|s: &mut Decision, tx: &mut Tx| {
                            if !s.accepted
                                && let Some(token) = s.data["token"].as_str()
                            {
                                let mut pipe = std::io::stdout().lock();
                                let _ = pipe.write_all(token.as_bytes()).and_then(|_| pipe.flush());
                            }
                            s.accepted = true;
                            tx.quit();
                        })
                        .build(k)
                        .key("confirm"),
                ),
        )
}
fn app() -> AppSpec<Decision> {
    AppSpec::new(
        "R-D Gen Doc · Подтверждение записи",
        (810., 590.),
        Decision::default,
        view,
    )
}
pub fn run() {
    let Ok(data) = serde_json::from_reader::<_, Value>(std::io::stdin().lock().take(524_288))
    else {
        return;
    };
    if data["token"]
        .as_str()
        .is_none_or(|t| t.len() != 32 || !t.bytes().all(|b| b.is_ascii_hexdigit()))
        || !matches!(data["mode"].as_str(), Some("save" | "release"))
        || !data["files"]["md"]["path"].is_string()
        || !data["diff"].is_array()
    {
        return;
    }
    app()
        .with_state(Decision {
            data,
            accepted: false,
        })
        .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_confirmation_accepts_the_request() {
        for (key, expected) in [("decline", false), ("confirm", true)] {
            let mut rt =
                rune::App::new(app()).headless_runtime((810., 590.), rune::Env::new(false, 1.));
            rt.state.data = serde_json::json!({
                "document": "ST-001", "mode": "save", "workspace": "Pilot", "token": "0".repeat(32),
                "files": {"md": {"path":"docs/ST-001.md","sha256":"a".repeat(64)}},
                "version": "b".repeat(64),
                "diff": [{"id":"s4.1","before":"A","after":"B"}]
            });
            let settle = |rt: &mut rune::Runtime<Decision>| {
                rt.frame(0.);
                rt.settle_all();
                rt.frame(1. / 60.);
            };
            settle(&mut rt);
            assert!(!rt.state.accepted);
            let (x, y) = rt.find(key).unwrap();
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            settle(&mut rt);
            assert_eq!(rt.state.accepted, expected, "{key} at {x},{y}");
        }
    }
}
