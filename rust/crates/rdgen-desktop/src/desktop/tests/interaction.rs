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
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.tab, 0);
    key(&mut rt, Key::Right);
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

    // Simulate a blocked storage worker using the real writer lock. The
    // renderer must accept input and revoke the pending document switch.
    let lock = storage::Writer::acquire().unwrap();
    rt.update(|s, tx| s.request(Action::New("ST".into(), "ST-003".into()), tx));
    settle(&mut rt);
    click(&mut rt, "save-continue");
    assert!(rt.state.job.is_some());
    fill(&mut rt, TITLE, "Продолжение при блокировке");
    assert_eq!(
        rt.state.workspace.document().title(),
        "Продолжение при блокировке"
    );
    drop(lock);
    until(&mut rt, |s| s.job.is_none());
    assert_eq!(rt.state.workspace.document().doc_id(), "ST-001");
    assert!(rt.state.dirty());
    assert!(!Path::new("docs/ST-003.md").exists());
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
                (3, &["preview", "copy-all"]),
                (4, &["remove-a1.t1", "up-a1.t1", "field-a1.t1.title"]),
                (5, &["append", "delete-revision", "field-last.description"]),
                (6, &["sheet-ok"]),
                (7, &["copy-release", "folder", "sheet-ok"]),
                (
                    8,
                    &[
                        "pick-md",
                        "pick-bundle",
                        "copy-docx",
                        "copy-md",
                        "pick-template",
                    ],
                ),
                (
                    9,
                    &[
                        "default-author",
                        "choose-factory",
                        "apply-config",
                        "sheet-ok",
                    ],
                ),
                (
                    10,
                    &["template-Code", "template-ST", "template-Basis", "sheet-ok"],
                ),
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

#[test]
fn section_buffers_are_lazy_and_preview_is_reused_only_for_same_generation() {
    let mut rt = runtime();
    rt.update(|s, _| {
        for i in 0..200 {
            s.workspace
                .apply(Command::Add {
                    field: "body.sections".into(),
                    parent_id: Some("s4".into()),
                    reference: None,
                    value: json!({"title":format!("Канал {i}")}),
                })
                .unwrap();
        }
        s.bind();
    });
    settle(&mut rt);
    assert!(!rt.state.inputs.contains_key("s4.200.body"));
    navigate(&mut rt, Key::Down, SCOPE);
    navigate(&mut rt, Key::Down, TERMS);
    navigate(&mut rt, Key::Down, "s4");
    navigate(&mut rt, Key::Down, "s4.1");
    assert!(rt.state.inputs.contains_key("s4.1.body"));
    assert!(!rt.state.inputs.contains_key("s4.2.body"));
    tab(&mut rt, 3);
    assert!(!rt.state.preview.text.is_empty());
    let first = rt.state.preview.text.as_ptr();
    tab(&mut rt, 0);
    tab(&mut rt, 3);
    assert_eq!(first, rt.state.preview.text.as_ptr());
    tab(&mut rt, 0);
    fill(&mut rt, "s4.1.body", "Изменена первая строка");
    tab(&mut rt, 3);
    assert!(rt.state.preview.text.contains("Изменена первая строка"));
}

#[test]
fn native_dialog_callbacks_save_copies_and_never_clobber_a_path() {
    let marker = "RDGEN_PICK_TEST";
    if std::env::var_os(marker).is_none() {
        let root = tempfile::tempdir().unwrap();
        let process = std::process::Command::new(std::env::current_exe().unwrap())
            .current_dir(root.path())
            .env(marker,"1")
            .args(["--exact","desktop::tests::interaction::native_dialog_callbacks_save_copies_and_never_clobber_a_path","--nocapture"])
            .status().unwrap();
        assert!(process.success());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("Проект.md");
    let copy = dir.path().join("Копия.md");
    let word = dir.path().join("Копия.docx");
    let mut source = State::default();
    scene(&mut source, 0);
    let original = source.workspace.preview().unwrap();
    fs::write(&input, &original).unwrap();
    let mut rt = runtime();
    click(&mut rt, "file");
    click(&mut rt, "pick-md");
    assert!(rt.file_dialog().is_some());
    rt.resolve_file_dialog(None).unwrap();
    settle(&mut rt);
    assert!(!rt.state.dirty());
    click(&mut rt, "file");
    click(&mut rt, "pick-md");
    rt.resolve_file_dialog(Some(input.clone())).unwrap();
    until(&mut rt, |s| {
        s.job.is_none() && !s.workspace.document().title().is_empty()
    });
    assert_eq!(rt.state.workspace.document(), source.workspace.document());
    assert!(rt.state.workspace.path().is_none());
    fill(&mut rt, TITLE, "Новое название");
    for (key, destination) in [("copy-md", &copy), ("copy-docx", &word)] {
        click(&mut rt, "file");
        click(&mut rt, key);
        rt.resolve_file_dialog(Some(destination.to_owned()))
            .unwrap();
        settle(&mut rt);
        until(&mut rt, |s| s.job.is_none());
        assert!(rt.state.message.is_ok(), "{:?}", rt.state.message);
        assert!(matches!(rt.state.dialog, Some(dialogs::Sheet::Release)));
        click(&mut rt, "sheet-ok");
    }
    assert!(
        fs::read_to_string(&copy)
            .unwrap()
            .contains("Новое название")
    );
    assert!(fs::read(&word).unwrap().starts_with(b"PK"));
    assert!(rt.state.dirty());
    let recovered = Workspace::recover(rt.state.workspace.checkpoint()).unwrap();
    assert_eq!(rt.state.workspace.preview(), recovered.preview());
    click(&mut rt, "file");
    click(&mut rt, "copy-md");
    rt.resolve_file_dialog(Some(input.clone())).unwrap();
    settle(&mut rt);
    until(&mut rt, |s| s.job.is_none());
    assert!(rt.state.message.is_err());
    assert_eq!(fs::read_to_string(&input).unwrap(), original);

    // A detached source and a workspace file with the same relative image name
    // must not be mixed. Keep the link intact during export and recovery.
    let link = "![Источник](image.png)";
    fill(&mut rt, PURPOSE, link);
    fs::create_dir_all("docs").unwrap();
    fs::write(
        "docs/image.png",
        include_bytes!("../../../../../../Assets/Burservis_B.png"),
    )
    .unwrap();
    let wrong = dir.path().join("Подмена.docx");
    click(&mut rt, "file");
    click(&mut rt, "copy-docx");
    rt.resolve_file_dialog(Some(wrong.clone())).unwrap();
    settle(&mut rt);
    until(&mut rt, |s| s.job.is_none());
    assert!(
        rt.state
            .message
            .as_ref()
            .unwrap_err()
            .contains("изображения")
    );
    assert!(!wrong.exists());
    let mut resumed = Workspace::recover(rt.state.workspace.checkpoint()).unwrap();
    assert!(resumed.save().is_err());
    assert!(resumed.export_form().is_err());
    let md = dir.path().join("Ссылка.md");
    resumed.export_copy(&md, false).unwrap();
    assert!(fs::read_to_string(md).unwrap().contains(link));
    assert_eq!(fs::read_to_string(input).unwrap(), original);
}

#[test]
fn unicode_title_cut_and_paste_go_through_rune_and_update_the_model() {
    let mut rt = runtime();
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    let title = "Программа технического обслуживания и поверки датчиков давления — ".repeat(5);
    let title = title.trim_end();
    fill(&mut rt, TITLE, title);
    key(&mut rt, Key::Command('a'));
    key(&mut rt, Key::Command('x'));
    assert_eq!(board.text().unwrap().as_str(), title);
    assert_eq!(rt.state.workspace.document().title(), "");
    key(&mut rt, Key::Command('v'));
    assert_eq!(rt.state.workspace.document().title(), title);
    tab(&mut rt, 3);
    assert!(rt.state.message.is_ok(), "{:?}", rt.state.message);
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Длинный заголовок.md");
    fs::write(&path, &rt.state.preview.text).unwrap();
    let decoded = Workspace::from_picker(&path).unwrap();
    assert_eq!(decoded.document().title(), title);
}

#[test]
fn paged_preview_can_reach_last_line_and_return_via_rune() {
    let mut rt = runtime();
    let body = format!("Первый\n{}\nПоследний", "а".repeat(24000));
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    rt.update(|s, _| {
        s.tab = 3;
        s.set_preview(body.clone());
    });
    settle(&mut rt);
    assert!(rt.state.preview.text.starts_with("Первый"));
    click(&mut rt, "copy-all");
    assert_eq!(board.text().unwrap().as_str(), body);
    click(&mut rt, "next-page");
    click(&mut rt, "next-page");
    assert!(rt.state.preview.text.contains("Последний"));
    click(&mut rt, "prev-page");
    click(&mut rt, "prev-page");
    assert!(rt.state.preview.text.starts_with("Первый"));
}

#[test]
fn settings_template_revision_and_save_before_new_preserve_the_original() {
    let marker = "RDGEN_USER_SETTINGS_TEST";
    if std::env::var_os(marker).is_none() {
        let root = tempfile::tempdir().unwrap();
        let process = std::process::Command::new(std::env::current_exe().unwrap())
            .current_dir(root.path())
            .env(marker,"1")
            .args(["--exact","desktop::tests::interaction::settings_template_revision_and_save_before_new_preserve_the_original","--nocapture"])
            .status().unwrap();
        assert!(process.success());
        return;
    }
    fs::create_dir("factory").unwrap();
    fs::write(
        "factory/T_BP.md",
        "---\ndoc_type: BP\napprover_role: Инженер\n---\n\n## 4 Система\n",
    )
    .unwrap();
    let config = r#"{"ConnectionStrings":{"DraftsDb":"Data Source=private.db"},"FactoryPaths":{"Root":"factory"},"UserSettings":{"DefaultAuthor":"Старый автор"}}"#;
    fs::write("appsettings.json", config).unwrap();
    let mut rt = runtime();
    until(&mut rt, |s| {
        !s.config.loading.is_busy() && s.config.current.author == "Старый автор"
    });
    let stale = rt.state.config.current.clone();
    tab(&mut rt, 1);
    click(&mut rt, "preferences");
    click(&mut rt, "default-author");
    key(&mut rt, Key::Command('a'));
    key(&mut rt, Key::Text("Новый автор".into()));
    click(&mut rt, "factory");
    key(&mut rt, Key::Command('a'));
    key(&mut rt, Key::Text("недоступная-папка".into()));
    click(&mut rt, "apply-config");
    until(&mut rt, |s| s.job.is_none());
    assert!(matches!(rt.state.dialog, Some(dialogs::Sheet::Preferences)));
    assert!(rt.state.message.is_err());
    assert!(!Path::new(".rdgen-state/settings.json").exists());
    click(&mut rt, "factory");
    key(&mut rt, Key::Command('a'));
    key(&mut rt, Key::Text("factory".into()));
    click(&mut rt, "apply-config");
    until(&mut rt, |s| {
        s.job.is_none() && !s.config.loading.is_busy() && s.config.current.author == "Новый автор"
    });
    assert_eq!(fs::read_to_string("appsettings.json").unwrap(), config);
    assert!(!Path::new("private.db").exists());
    assert!(stale.save().is_err());
    tab(&mut rt, 0);
    navigate(&mut rt, Key::End, LOG);
    fill(&mut rt, "number", "5");
    fill(&mut rt, "date", "10.12.2026");
    fill(&mut rt, "reviewer", "Проверил");
    fill(&mut rt, "description", "Новый выпуск");
    click(&mut rt, "append");
    key(&mut rt, Key::Escape);
    assert!(rt.state.workspace.document().change_log().is_empty());
    click(&mut rt, "append");
    click(&mut rt, "confirm-register");
    assert_eq!(rt.state.workspace.document().meta("author"), "Новый автор");
    assert_eq!(rt.state.workspace.document().revision(), "5");

    click(&mut rt, "file");
    click(&mut rt, "pick-template");
    until(&mut rt, |s| {
        !s.read.is_busy() && !s.config.loading.is_busy()
    });
    click(&mut rt, "template-BP");
    assert!(rt.state.files.code.text.starts_with("BP-"));
    click(&mut rt, "new");
    click(&mut rt, "save-continue");
    until(&mut rt, |s| s.job.is_none());
    assert_eq!(
        rt.state.workspace.document().doc_type(),
        "BP",
        "{:?}",
        rt.state.message
    );
    assert_eq!(
        rt.state.workspace.document().meta("approver_role"),
        "Инженер"
    );
    assert!(
        fs::read_to_string("docs/ST-001.md")
            .unwrap()
            .contains("Новый автор")
    );
}

#[test]
fn automatically_proposed_draft_id_stops_after_manual_input() {
    let mut s = State::default();
    s.regenerate();
    s.inputs
        .insert("meta.department".into(), TextEdit::new("MFG"));
    s.changed("meta.department");
    assert!(s.workspace.document().doc_id().contains("MFG"));
    s.inputs.insert(CODE.into(), TextEdit::new("ST-127"));
    s.changed(CODE);
    s.inputs
        .insert("meta.department".into(), TextEdit::new("QHSE"));
    s.changed("meta.department");
    assert_eq!(s.workspace.document().doc_id(), "ST-127");
    s.inputs.insert(CODE.into(), TextEdit::new("../file"));
    s.changed(CODE);
    assert!(s.ready().is_err());
    assert_eq!(s.workspace.document().doc_id(), "ST-127");
}

#[test]
fn tab_and_shift_tab_return_to_the_same_control() {
    let mut rt = runtime();
    rt.update(|_, tx| tx.focus("file", true));
    settle(&mut rt);
    key(&mut rt, Key::Tab);
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.focused && e.key.as_deref() == Some("file"))
    );
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods {
            shift: true,
            ..Default::default()
        },
    });
    settle(&mut rt);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.focused && e.key.as_deref() == Some("file"))
    );
}

#[test]
fn unchanged_panels_reuse_rune_elements_but_edits_and_tree_toggles_remain_visible() {
    let mut rt = runtime();
    rt.verify_memos(rune::memo::MemoVerifyMode::STRICT);
    click(&mut rt, "field-meta.title");
    let revision = rt.state.tree_revision;
    rt.key(KeyEvent {
        mods: Mods::default(),
        key: Key::Text("Контроль".into()),
    });
    rt.frame(0.);
    assert!(rt.frame_cache_counts().memo_hits >= 3);
    settle(&mut rt);
    assert_eq!(rt.state.tree_revision, revision);
    assert_eq!(rt.state.workspace.document().title(), "Контроль");

    navigate(&mut rt, Key::Down, SCOPE);
    navigate(&mut rt, Key::Down, TERMS);
    navigate(&mut rt, Key::Down, "s4");
    click(&mut rt, "add-child");
    fill(&mut rt, "s4.1.title", "Канал");
    let shows_child = |rt: &Runtime<State>| {
        rt.elements()
            .iter()
            .any(|element| element.text.as_deref() == Some("4.1. Канал"))
    };
    assert!(shows_child(&rt));
    navigate(&mut rt, Key::Left, "s4");
    navigate(&mut rt, Key::Left, "s4");
    assert!(!shows_child(&rt));
    navigate(&mut rt, Key::Right, "s4");
    assert!(shows_child(&rt));
    click(&mut rt, "dark");
    assert!(shows_child(&rt));
    assert!(rt.stale_memo_reuses().is_empty());
}

#[test]
fn about_follows_the_theme_and_preserves_layout_links_and_default_action() {
    let mut rt = runtime();
    click(&mut rt, "field-meta.title");
    key(&mut rt, Key::Function(1));
    let elements = rt.elements();
    let control = |id: &str| {
        elements
            .iter()
            .find(|e| e.key.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("missing {id}"))
    };
    let [x, y, w, h] = control("sheet-dialog").rect;
    assert!((w - 420.).abs() < 1.);
    assert!((x + w / 2. - 450.).abs() < 1.);
    assert!((y + h / 2. - 300.).abs() < 1.);
    assert!((control("about-logo").rect[2] - 200.).abs() < 1.);
    let version = option_env!("RDGEN_PILOT_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
    for label in [
        "Генератор документации",
        &format!("v{version}"),
        "Семенишин Руслан",
        "Powered by Obsidian",
    ] {
        assert!(
            elements.iter().any(|e| e.text.as_deref() == Some(label)),
            "{label}"
        );
    }
    let k = &rt.state.light;
    assert_eq!(control("sheet-ok").fill, k.c.bg_button_neutral);
    assert_eq!(control("sheet-dialog").fill, k.c.bg_base);
    assert_eq!(control("sheet-dialog").radius, k.radius.xl);
    assert!(control("sheet-ok").focused);
    key(&mut rt, Key::Enter);
    assert!(rt.state.dialog.is_none());
    assert!(rt.take_url_requests().is_empty());
    assert!(rt.state.inputs[TITLE].focused);

    click(&mut rt, "dark");
    click(&mut rt, "about");
    let elements = rt.elements();
    let dialog = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("sheet-dialog"))
        .unwrap();
    assert_eq!(dialog.fill, rt.state.dark.c.bg_base);
    assert_eq!(dialog.radius, rt.state.dark.radius.xl);
    click(&mut rt, "about-company");
    click(&mut rt, "about-obsidian");
    assert_eq!(
        rt.take_url_requests(),
        ["https://www.burservis.ru/niokr", "https://obsidian.md"]
    );
    click(&mut rt, "sheet-ok");
    assert!(rt.state.dialog.is_none());
}

#[test]
fn editor_and_tabs_use_the_active_kit() {
    let mut rt = runtime();
    for dark in [false, true] {
        if dark {
            click(&mut rt, "dark");
        }
        let k = if dark {
            &rt.state.dark
        } else {
            &rt.state.light
        };
        let elements = rt.elements();
        let find = |key: &str| {
            elements
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap()
        };
        assert_eq!(find("field-meta.title").radius, k.radius.md);
        assert_eq!(find("export-form").fill, k.c.bg_icon_button_contrast);
        assert_eq!(
            find("about").accessible_name.as_deref(),
            Some("О программе")
        );
        assert_eq!(
            find("indicator").fill,
            k.metrics.segmented_look.unwrap().indicator_fill
        );
        assert_eq!(elements.iter().filter(|e| e.role == "tab").count(), 4);
        let x = find("indicator").rect[0];
        click(&mut rt, "segment1");
        assert_eq!(rt.state.tab, 1);
        let elements = rt.elements();
        let indicator = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("indicator"))
            .unwrap();
        assert!(indicator.rect[0] > x && indicator.rect[2] > 0. && indicator.rect[3] > 0.);
        click(&mut rt, "segment0");
        assert_eq!(rt.state.tab, 0);
    }
}

#[test]
fn long_title_and_release_fit_the_narrow_toolbar() {
    let mut rt = runtime();
    rt.update(|s, _| {
        scene(s, 0);
        s.release = Some("out/ST-001.docx".into());
    });
    settle(&mut rt);
    let title = "Программа и методика испытаний ".repeat(9);
    fill(&mut rt, TITLE, &title);
    let elements = rt.elements();
    let rect = |key: &str| {
        elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap()
            .rect
    };
    for keys in [
        &[
            "file",
            "save",
            "validate",
            "export-form",
            "release",
            "dark",
            "about",
        ][..],
        &["tabs", "document-status", "revision"],
        &["document-title"],
    ] {
        let mut edge = 0.;
        for key in keys {
            let [x, _, w, _] = rect(key);
            assert!(
                x >= edge - 1. && w > 0. && x + w <= 901.,
                "{key} x={x} w={w} prev={edge}"
            );
            edge = x + w;
        }
    }
    assert_eq!(rt.state.workspace.document().title(), title);
}

#[test]
fn clearing_a_name_shows_a_hint_without_filling_the_value() {
    fn shows_hint(rt: &mut Runtime<State>, id: &str) -> bool {
        settle(rt);
        let frame = rt.frame_snapshot(0.).snapshot;
        let elements = rt.elements();
        let [x, y, w, h] = elements
            .iter()
            .find(|e| e.key.as_deref() == Some(id))
            .unwrap()
            .rect;
        frame.commands.iter().any(|op| {
            let rune::PaintCommand::Text(run) = op else {
                return false;
            };
            run.placeholder
                && run.display.starts_with("ФИО")
                && (x..x + w).contains(&run.baseline_origin[0])
                && (y..y + h).contains(&run.baseline_origin[1])
        })
    }

    fn clear_and_retype(rt: &mut Runtime<State>, id: &str) {
        click(rt, id);
        key(rt, Key::Command('a'));
        key(rt, Key::Backspace);
        assert!(shows_hint(rt, id), "{id}");
        if id.starts_with("field-last.") || id == "field-meta.approver" {
            rt.state.ready().unwrap();
            let md = rt.state.workspace.preview().unwrap();
            let doc = rt.state.workspace.document();
            match id {
                "field-last.author" => {
                    assert!(doc.change_log()[0].author.is_empty() && doc.meta("author").is_empty());
                    assert!(md.contains("| ФИО | Анна |"));
                }
                "field-last.reviewer" => {
                    assert!(doc.change_log()[0].reviewer.is_empty());
                    assert!(md.contains("| Анна | ФИО |"));
                }
                _ => {
                    assert!(doc.meta("approver").is_empty());
                    assert!(md.contains("ФИО утверждающего"));
                }
            }
        }
        key(rt, Key::Text("Анна".into()));
        assert!(!shows_hint(rt, id), "{id}");
    }

    let mut rt = runtime();
    until(&mut rt, |s| !s.config.loading.is_busy());
    navigate(&mut rt, Key::End, LOG);
    rt.update(|s, _| s.config.current.author = "Орлов".into());
    settle(&mut rt);
    assert!(rt.frame_snapshot(0.).snapshot.commands.iter().any(|op|
        matches!(op, rune::PaintCommand::Text(run) if run.placeholder && run.display.as_ref() == "ФИО · Орлов")
    ));
    assert!(rt.state.inputs["author"].text.is_empty());
    fill(&mut rt, "date", "27.12.2026");
    fill(&mut rt, "description", "Выпуск");
    for id in ["author", "reviewer"] {
        fill(&mut rt, id, "Иван");
        clear_and_retype(&mut rt, &format!("field-{id}"));
        assert_eq!(rt.state.inputs[id].text, "Анна");
    }
    click(&mut rt, "append");
    for id in ["last.author", "last.reviewer"] {
        clear_and_retype(&mut rt, &format!("field-{id}"));
        assert_eq!(rt.state.inputs[id].text, "Анна");
    }
    tab(&mut rt, 1);
    fill(&mut rt, "meta.approver", "Иван");
    clear_and_retype(&mut rt, "field-meta.approver");
    assert_eq!(rt.state.workspace.document().meta("approver"), "Анна");
    assert!(!shows_hint(&mut rt, "field-meta.protocol"));
    click(&mut rt, "preferences");
    click(&mut rt, "default-author");
    key(&mut rt, Key::Text("Иван".into()));
    clear_and_retype(&mut rt, "default-author");
}

#[test]
fn revision_fields_accept_line_breaks_and_fit_the_small_window() {
    let mut rt = runtime();
    navigate(&mut rt, Key::End, LOG);
    fill(&mut rt, "date", "27.12.2026");
    fill(&mut rt, "author", "Автор");
    fill(&mut rt, "reviewer", "Проверил");
    fill(&mut rt, "description", "Раздел 4");
    key(&mut rt, Key::Enter);
    key(&mut rt, Key::Text("Уточнено основание".into()));
    click(&mut rt, "append");
    assert_eq!(
        rt.state.workspace.document().change_log()[0].description,
        "Раздел 4\nУточнено основание"
    );
    for id in ["field-description", "field-last.description"] {
        let [_, y, _, h] = rt
            .elements()
            .iter()
            .find(|e| e.key.as_deref() == Some(id))
            .unwrap()
            .rect;
        assert!(h >= 60. && y + h <= 561., "{id} y={y} h={h}");
    }
    fill(&mut rt, "last.description", "Новая запись");
    key(&mut rt, Key::Enter);
    key(&mut rt, Key::Text("Строка 2".into()));
    assert_eq!(
        rt.state.workspace.document().change_log()[0].description,
        "Новая запись\nСтрока 2"
    );

    tab(&mut rt, 1);
    rt.update(|_, tx| tx.focus("field-meta.footer_text", true));
    settle(&mut rt);
    key(&mut rt, Key::Command('a'));
    key(&mut rt, Key::Text("Контрольный".into()));
    key(&mut rt, Key::Enter);
    key(&mut rt, Key::Text("экземпляр".into()));
    assert_eq!(
        rt.state.workspace.document().meta("footer_text"),
        "Контрольный\nэкземпляр"
    );
    let [_, y, _, h] = rt
        .elements()
        .iter()
        .find(|e| e.key.as_deref() == Some("field-meta.footer_text"))
        .unwrap()
        .rect;
    assert!(h >= 40. && y + h <= 561., "footer y={y} h={h}");
}

#[test]
fn appendix_padding_belongs_to_the_card_and_not_the_scroll_view() {
    let mut state = State::default();
    scene(&mut state, 4);
    let mut rt = Runtime::new(state, view::render, (900., 600.), Env::new(false, 1.));
    for (id, inset) in [("a1.t1", 8.), ("a1", 10.)] {
        rt.update(|s, _| s.select_section(id));
        settle(&mut rt);
        let all = rt.elements();
        let card = all
            .iter()
            .find(|e| e.key.as_deref() == Some("appendix-card"))
            .unwrap();
        assert_eq!(card.radius, rt.state.light.radius.md);
        let key = format!("field-{id}.title");
        let title = all.iter().find(|e| e.key.as_deref() == Some(&key)).unwrap();
        assert!(
            (title.rect[0] - card.rect[0] - inset).abs() <= 1.,
            "{id} {:?} {:?}",
            card.rect,
            title.rect
        );
    }
}

#[test]
fn deleting_a_section_keeps_focus_on_the_selected_row_without_framing_the_tree() {
    use rune::PaintCommand;

    fn check(rt: &mut Runtime<State>, selected: &str, keyboard: bool) {
        assert_eq!(rt.state.active, selected);
        assert!(rt.state.tree.is_selected(selected));
        let frame = rt.frame_snapshot(0.).snapshot;
        let elements = rt.elements();
        let idx = |key| {
            elements
                .iter()
                .position(|e| e.key.as_deref() == Some(key))
                .unwrap()
        };
        let tree = idx("tree");
        let row = idx(selected);
        assert!(elements[tree].focused);
        let outlined = |index| {
            frame.commands.iter().any(|op| {
                matches!(op, PaintCommand::Outline { element_index: Some(i), .. } if *i == index)
            })
        };
        assert!(!outlined(tree));
        assert_eq!(outlined(row), keyboard);
    }

    for dark in [false, true] {
        let mut rt = app().headless_runtime((900., 600.), Env::new(dark, 1.));
        settle(&mut rt);
        click(&mut rt, "s4");
        click(&mut rt, "remove-section");
        click(&mut rt, "discard-confirm");
        assert_eq!(rt.state.workspace.document().sections().len(), 4);
        check(&mut rt, "s4", false);
        key(&mut rt, Key::Down);
        check(&mut rt, "s5", true);
    }
}

#[test]
fn file_close_and_outline_navigation_keep_keyboard_context() {
    let mut rt = runtime();
    click(&mut rt, "file");
    let all = rt.elements();
    let close = all
        .iter()
        .find(|e| e.key.as_deref() == Some("sheet-ok"))
        .unwrap();
    assert_eq!(close.accessible_name.as_deref(), Some("Закрыть"));
    assert_ne!(close.fill, rt.state.light.c.bg_icon_button_contrast);
    for _ in 0..8 {
        if rt
            .elements()
            .iter()
            .any(|e| e.focused && e.key.as_deref() == Some("sheet-ok"))
        {
            break;
        }
        key(&mut rt, Key::Tab);
    }
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.focused && e.key.as_deref() == Some("sheet-ok"))
    );
    key(&mut rt, Key::Enter);
    assert!(rt.state.dialog.is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.focused && e.key.as_deref() == Some("file"))
    );
    for id in [SCOPE, TERMS, "s4", "s5", "s6", "s7"] {
        navigate(&mut rt, Key::Down, id);
    }
    assert!(rt.elements().iter().any(|e| e.role == "status"
        && e.text.as_deref() == Some("7. Требования надежности и безопасности")));
    let mut wide = app().headless_runtime((1200., 800.), Env::new(false, 1.));
    settle(&mut wide);
    assert!(
        wide.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("outline") && e.rect[2] >= 340.)
    );
}

#[test]
fn catalog_refresh_keeps_the_type_picker_and_its_keyboard_selection() {
    let dir = tempfile::tempdir().unwrap();
    let types = dir.path().join("типы_документов");
    fs::create_dir(&types).unwrap();
    fs::write(
        types.join("ST.md"),
        "---\ndoc_type: ST\nlabel: Стандарт\n---\n",
    )
    .unwrap();
    let report = storage::obsidian::inspect_read_only(dir.path()).unwrap();
    let mut rt = runtime();
    rt.update(|s, _| s.tab = 2);
    settle(&mut rt);
    click(&mut rt, "kind-trigger");
    key(&mut rt, Key::Home);
    key(&mut rt, Key::Down);
    rt.update(move |s, _| s.references.install(Ok(report)));
    settle(&mut rt);
    assert_eq!(rt.state.references.open, Some("kind"));
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.references.open, None);
    click(&mut rt, "new-id");
    key(&mut rt, Key::Text("BP-011".into()));
    click(&mut rt, "new");
    until(&mut rt, |s| s.job.is_none());
    assert_eq!(rt.state.workspace.document().doc_type(), "BP");
}

#[test]
fn picker_frames_match_their_inputs() {
    fn aligned(rt: &Runtime<State>, input: &str, picker: &str) -> [f32; 4] {
        let elements = rt.elements();
        let rect = |id: &str| {
            elements
                .iter()
                .find(|e| e.key.as_deref() == Some(id))
                .unwrap_or_else(|| panic!("missing {id}"))
                .rect
        };
        let [_, y, _, h] = rect(input);
        let trigger = rect(picker);
        assert_eq!(h, 32., "{input}");
        assert_eq!((trigger[1], trigger[3]), (y, h), "{picker}");
        trigger
    }

    for (dark, scale) in [(false, 1.), (true, 1.5)] {
        let mut rt = app().headless_runtime((900., 1200.), Env::new(dark, scale));
        rt.update(|s, _| {
            scene(s, 1);
            for flag in ["division", "discipline", "language"] {
                s.workspace
                    .apply(Command::Set {
                        field: format!("meta.{flag}_enabled"),
                        value: true.into(),
                    })
                    .unwrap();
            }
            s.rejected
                .insert("meta.department".into(), "Проверьте значение".into());
        });
        settle(&mut rt);
        for field in [
            "approver_role",
            "department",
            "division_code",
            "discipline_code",
        ] {
            aligned(
                &rt,
                &format!("field-meta.{field}"),
                &format!("pick-meta.{field}-trigger"),
            );
        }
        aligned(&rt, "field-meta.language_code", "pick-language-trigger");
        let [x, y, w, _] = aligned(&rt, "field-meta.status", "pick-meta.status-trigger");
        // The extra height must also be clickable, not just painted.
        let (x, y) = (x + w / 2., y + 3.);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert_eq!(rt.state.references.open, Some("meta.status"));
        key(&mut rt, Key::Home);
        key(&mut rt, Key::Enter);
        assert_eq!(rt.state.references.open, None);
        assert_eq!(
            rt.state.inputs["meta.status"].text,
            rt.state.references.rows["statuses"][0].code
        );
        aligned(&rt, "field-meta.status", "pick-meta.status-trigger");

        rt.update(|s, _| s.tab = 2);
        settle(&mut rt);
        aligned(&rt, "new-id", "kind-trigger");
    }
}

#[test]
fn input_edges_follow_hover_focus_and_errors_without_resizing() {
    use rune::{Color, PaintCommand};

    // Inspect the resolved paint, including hover transitions, not only the view's base tokens.
    fn edge(rt: &mut Runtime<State>, id: &str) -> ([f32; 4], Color, f32) {
        settle(rt);
        let frame = rt.frame_snapshot(0.).snapshot;
        let elements = rt.elements();
        let node = elements
            .iter()
            .position(|e| e.key.as_deref() == Some(id))
            .unwrap();
        let (color, width) = frame
            .commands
            .iter()
            .rev()
            .find_map(|op| match op {
                PaintCommand::Border {
                    element_index: Some(i),
                    color,
                    widths,
                    ..
                } if *i == node => Some((*color, widths[0])),
                PaintCommand::Outline {
                    element_index: Some(i),
                    color,
                    width,
                    ..
                } if *i == node => Some((*color, *width)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no frame for {id}"));
        (elements[node].rect, color, width)
    }

    let title = "field-s4.1.title";
    let body = "field-s4.1.body";
    for dark in [false, true] {
        let mut rt = app().headless_runtime((900., 600.), Env::new(dark, 1.));
        rt.update(|s, _| scene(s, 0));
        let c = if dark {
            rt.state.dark.c
        } else {
            rt.state.light.c
        };
        settle(&mut rt);
        let (bounds, color, width) = edge(&mut rt, title);
        assert_eq!((color, width), (c.border_strong, 1.));
        let (x, y) = rt.find(title).unwrap();
        rt.pointer_move(x, y);
        assert_eq!(edge(&mut rt, title), (bounds, c.border_hover, 1.));
        assert!(!rt.state.inputs["s4.1.title"].focused);
        click(&mut rt, title);
        let focused = (bounds, c.border_focus, 2.);
        assert_eq!(edge(&mut rt, title), focused);
        let (x, y) = rt.find(body).unwrap();
        rt.pointer_move(x, y);
        assert_eq!(edge(&mut rt, title), focused);
        let body_bounds = edge(&mut rt, body).0;
        assert_eq!(edge(&mut rt, body), (body_bounds, c.border_hover, 1.));
        key(&mut rt, Key::Tab);
        assert_eq!(edge(&mut rt, body), (body_bounds, c.border_focus, 2.));
        assert_eq!(edge(&mut rt, title), (bounds, c.border_strong, 1.));
        fill(&mut rt, "s4.1.title", " ");
        assert!(rt.state.rejected.contains_key("s4.1.title"));
        assert_eq!(edge(&mut rt, title).1, c.danger.fg);
        key(&mut rt, Key::Tab);
        assert!(!rt.state.inputs["s4.1.title"].focused);
        assert_eq!(edge(&mut rt, title).1, c.danger.fg);
        fill(&mut rt, "s4.1.title", "Сверка");
        assert_eq!(edge(&mut rt, title), focused);

        tab(&mut rt, 3);
        let (x, y) = rt.find("preview").unwrap();
        rt.pointer_move(x, y);
        assert_eq!(edge(&mut rt, "preview").1, c.border_strong);
        click(&mut rt, "preview");
        assert_eq!(edge(&mut rt, "preview").1, c.border_focus);
    }
}
