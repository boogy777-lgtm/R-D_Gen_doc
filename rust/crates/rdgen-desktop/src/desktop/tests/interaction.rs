use super::*;

#[test]
fn editor_ime_undo_redo_and_scoped_shortcuts() {
    let mut rt = runtime();
    click(&mut rt, "field-meta.title");
    rt.ime(rune::Ime::Preedit("測".into(), None, vec![]));
    settle(&mut rt);
    assert_eq!(rt.state.workspace.document().title(), "");
    rt.ime(rune::Ime::Commit("測定".into()));
    settle(&mut rt);
    assert_eq!(rt.state.workspace.document().title(), "測定");
    key(&mut rt, Key::Command('z'));
    assert_eq!(rt.state.workspace.document().title(), "");
    rt.key(KeyEvent {
        key: Key::Command('z'),
        mods: Mods {
            cmd: true,
            shift: true,
            ..Default::default()
        },
    });
    settle(&mut rt);
    assert_eq!(rt.state.workspace.document().title(), "測定");
    key(&mut rt, Key::Command('2'));
    assert_eq!(rt.state.tab, 1);
    key(&mut rt, Key::Function(1));
    assert!(matches!(rt.state.dialog, Some(dialogs::Sheet::About)));
    key(&mut rt, Key::Command('4'));
    assert_eq!(rt.state.tab, 1);
    key(&mut rt, Key::Escape);
    assert!(rt.state.dialog.is_none());
    key(&mut rt, Key::Command('o'));
    assert_eq!(rt.state.tab, 2);
    key(&mut rt, Key::Function(5));
    key(&mut rt, Key::Command('n'));
    key(&mut rt, Key::Text("NEW-011".into()));
    assert_eq!(rt.state.files.code.text, "NEW-011");
    assert_eq!(rt.state.workspace.document().title(), "測定");
}

#[test]
fn table_context_menu_and_confirmation_preserve_unsaved_input() {
    let marker = "RDGEN_DOCS_TRASH";
    if std::env::var_os(marker).is_none() {
        let root = tempfile::tempdir().unwrap();
        let process = std::process::Command::new(std::env::current_exe().unwrap())
            .current_dir(root.path())
            .env(marker,"1")
            .args(["--exact","desktop::tests::interaction::table_context_menu_and_confirmation_preserve_unsaved_input","--nocapture"])
            .status().unwrap();
        assert!(process.success());
        return;
    }
    let mut rt = runtime();
    let mut workspace = Workspace::default();
    workspace.create("ST-002").unwrap();
    let path = workspace.save().unwrap();
    fill(&mut rt, TITLE, "Оставить в форме");
    tab(&mut rt, 2);
    click(&mut rt, "suggest-id");
    assert!(rt.state.files.code.text.starts_with("ST-RUS-BUR-"));
    let first = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some("ST-002"))
        .unwrap();
    let [x, y, w, h] = first.rect;
    let (x, y) = (x + w * 0.5, y + h * 0.5);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    settle(&mut rt);
    assert!(rt.state.files.menu.is_some());
    key(&mut rt, Key::Escape);
    assert!(rt.state.files.menu.is_none());
    click(&mut rt, "trash");
    assert!(matches!(rt.state.pending, Some(Action::Trash(_))));
    key(&mut rt, Key::Escape);
    assert!(Path::new(&path).is_file());
    click(&mut rt, "trash");
    let original = fs::read_to_string(&path).unwrap();
    let changed = original.replace("ST-002", "ST-003");
    fs::write(&path, &changed).unwrap();
    click(&mut rt, "discard-confirm");
    until(&mut rt, |s| s.job.is_none());
    assert!(rt.state.message.is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    tab(&mut rt, 2);
    rt.update(|_, tx| tx.focus("saved", true));
    settle(&mut rt);
    key(&mut rt, Key::Home);
    key(&mut rt, Key::Delete);
    assert!(matches!(rt.state.pending, Some(Action::Trash(_))));
    click(&mut rt, "discard-confirm");
    until(&mut rt, |s| s.job.is_none() && !s.read.is_busy());
    assert!(!Path::new(&path).exists());
    let trash = fs::read_dir(".rdgen-state/trash")
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(
        fs::read_to_string(trash.join("ST-002.md")).unwrap(),
        changed
    );
    assert_eq!(rt.state.workspace.document().title(), "Оставить в форме");
    let previous = rt.state.files.code.text.to_lowercase();
    fs::write(format!("docs/{previous}.MD"), "broken").unwrap();
    tab(&mut rt, 2);
    click(&mut rt, "suggest-id");
    assert_ne!(rt.state.files.code.text.to_lowercase(), previous);
}

#[test]
fn background_save_preserves_subsequent_typing_and_open_never_discards_new_edits() {
    let marker = "RDGEN_BUSY_SAVE";
    if std::env::var_os(marker).is_none() {
        let root = tempfile::tempdir().unwrap();
        let process = std::process::Command::new(std::env::current_exe().unwrap())
            .current_dir(root.path())
            .env(marker,"1")
            .args(["--exact","desktop::tests::interaction::background_save_preserves_subsequent_typing_and_open_never_discards_new_edits","--nocapture"])
            .status().unwrap();
        assert!(process.success());
        return;
    }
    let mut rt = runtime();
    fill(&mut rt, TITLE, "Первая версия");
    rt.update(|s, _| {
        s.save();
        s.inputs.insert(TITLE.into(), TextEdit::new("Продолжение"));
        s.changed(TITLE);
    });
    until(&mut rt, |s| s.job.is_none());
    let path = "docs/ST-001.md";
    assert!(fs::read_to_string(path).unwrap().contains("Первая версия"));
    assert_eq!(rt.state.workspace.document().title(), "Продолжение");
    assert!(rt.state.workspace.dirty());
    key(&mut rt, Key::Command('s'));
    until(&mut rt, |s| s.job.is_none());
    assert!(
        fs::read_to_string(path).unwrap().contains("Продолжение"),
        "{:?}",
        rt.state.message
    );
    assert!(!rt.state.dirty());
    let saved = rt.state.workspace.list().unwrap().remove(0);
    rt.update(|s, _| {
        s.open_file(saved.clone());
        s.pending = Some(Action::RemoveSection("s4".into()));
    });
    until(&mut rt, |s| s.job.is_none());
    assert!(rt.state.message.is_err());
    assert!(matches!(rt.state.pending, Some(Action::RemoveSection(_))));
    key(&mut rt, Key::Escape);
    rt.update(|s, _| {
        s.open_file(saved.clone());
        s.files.code = TextEdit::new("ST-002");
    });
    until(&mut rt, |s| s.job.is_none());
    assert!(rt.state.message.is_ok());
    assert_eq!(rt.state.files.code.text, "ST-002");
    rt.update(|s, _| {
        s.open_file(saved);
        s.inputs
            .insert(TITLE.into(), TextEdit::new("После открытия"));
        s.changed(TITLE);
    });
    until(&mut rt, |s| s.job.is_none());
    assert!(rt.state.message.is_err());
    assert_eq!(rt.state.workspace.document().title(), "После открытия");
}

#[test]
fn editor_controls_visible_at_four_scales_and_both_appearances() {
    for scale in [1., 1.25, 1.5, 2.] {
        for dark in [false, true] {
            for (scene_id, controls) in [
                (
                    0,
                    &[
                        "add-section",
                        "add-child",
                        "remove-section",
                        "up-s4.1",
                        "indent-s4.1",
                        "save",
                        "export-form",
                        "about",
                    ][..],
                ),
                (
                    1,
                    &["field-meta.approver", "field-meta.protocol", "validate"],
                ),
                (
                    2,
                    &[
                        "new",
                        "new-id",
                        "open",
                        "trash",
                        "export-saved",
                        "draft-import",
                        "suggest-id",
                    ],
                ),
                (3, &["preview"]),
                (4, &["remove-a1.t1", "up-a1.t1", "field-a1.t1.title"]),
                (5, &["append", "delete-revision", "field-last.description"]),
                (6, &["sheet-ok"]),
                (7, &["copy-release", "folder", "sheet-ok"]),
            ] {
                let mut state = State::default();
                scene(&mut state, scene_id);
                let mut rt = Runtime::new(state, view::render, (900., 600.), Env::new(dark, scale));
                settle(&mut rt);
                let elements = rt.elements();
                for &key in controls {
                    let element = elements
                        .iter()
                        .find(|e| e.key.as_deref() == Some(key))
                        .unwrap_or_else(|| panic!("missing {key}"));
                    let [x, y, w, h] = element.rect;
                    assert!(
                        w > 0. && h > 0. && x >= 0. && y >= 0. && x + w <= 901. && y + h <= 601.,
                        "{scale} {dark} {scene_id} {key} {:?}",
                        element.rect
                    );
                    if element.focusable {
                        assert!(
                            element.accessible_name.is_some(),
                            "{key} lacks an accessibility label"
                        );
                    }
                }
            }
        }
    }
}
