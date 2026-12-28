//! Run each file-writing Rune session in a child with its own empty workspace.
use super::*;

fn isolated(name: &str, run: impl FnOnce()) {
    const MARKER: &str = "RDGEN_RUNE_018";
    if std::env::var(MARKER).as_deref() == Ok(name) {
        run();
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .current_dir(dir.path())
        .env(MARKER, name)
        .arg("--exact")
        .arg(format!("desktop::tests::parity::{name}"))
        .arg("--nocapture")
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn numbering_carries_only_selected_segments() {
    isolated("numbering_carries_only_selected_segments", || {
        let mut rt = runtime();
        until(&mut rt, |s| s.references.rows.contains_key("departments"));
        fill(&mut rt, TITLE, "Закрываемое дело");
        rt.update(|s, _| {
            references::choose(s, "meta.department", "SD");
            let label = &s.inputs["meta.department"].text;
            assert_eq!(
                s.references.department_code(&label.to_lowercase()),
                Some("SD")
            );
            s.workspace
                .apply(Command::Set {
                    field: "meta.division_enabled".into(),
                    value: true.into(),
                })
                .unwrap();
            references::choose(s, "meta.division_code", "SD-NNB");
            assert_eq!(s.workspace.document().meta("division_code"), "NNB");
        });
        tab(&mut rt, 2);
        click(&mut rt, "suggest-id");
        assert_eq!(rt.state.files.code.text, "ST-RUS-BUR-SD-NNB-001");
        click(&mut rt, "new");
        click(&mut rt, "discard-confirm");
        until(&mut rt, |s| s.job.is_none());
        assert_eq!(
            rt.state.workspace.document().doc_id(),
            "ST-RUS-BUR-SD-NNB-001"
        );
        assert_eq!(rt.state.workspace.document().meta("division_code"), "NNB");
        assert!(rt.state.workspace.document().title().is_empty());
        assert!(rt.state.automatic_code);
        rt.update(|s, _| references::choose(s, "meta.division_code", "SD-TECH"));
        assert_eq!(
            rt.state.workspace.document().doc_id(),
            "ST-RUS-BUR-SD-TECH-001"
        );
        rt.update(|s, _| references::choose(s, "meta.division_code", "RD-DCS"));
        assert!(rt.state.message.is_err());
        assert_eq!(rt.state.workspace.document().meta("division_code"), "TECH");
        tab(&mut rt, 1);
        rt.update(|_, tx| tx.focus("field-meta.doc_id", true));
        settle(&mut rt);
        assert!(!rt.state.automatic_code);
        rt.update(|s, _| references::choose(s, "meta.division_code", "SD-NNB"));
        assert_eq!(
            rt.state.workspace.document().doc_id(),
            "ST-RUS-BUR-SD-TECH-001"
        );
        tab(&mut rt, 2);
        click(&mut rt, "suggest-id");
        key(&mut rt, Key::Command('a'));
        rt.ime(rune::Ime::Preedit("Номер".into(), None, vec![]));
        settle(&mut rt);
        key(&mut rt, Key::Enter);
        assert!(rt.state.pending.is_none());
        assert!(rt.state.job.is_none());
        rt.ime(rune::Ime::Commit("Номер-вручную".into()));
        settle(&mut rt);
        key(&mut rt, Key::Enter);
        click(&mut rt, "discard-confirm");
        until(&mut rt, |s| s.job.is_none());
        assert!(!rt.state.automatic_code);
        assert_eq!(rt.state.workspace.document().doc_id(), "Номер-вручную");
        assert_eq!(rt.state.workspace.document().meta("division_code"), "");
    });
}

#[test]
fn import_images_preserves_bytes_and_rejects_collisions() {
    isolated(
        "import_images_preserves_bytes_and_rejects_collisions",
        || {
            let mut rt = runtime();
            let dir = tempfile::tempdir().unwrap();
            let input = dir.path().join("Оригинал.md");
            let nested = "Схемы/датчик 1.png";
            let png = include_bytes!("../../../../../../Assets/Burservis_B.png");
            let mut source = State::default();
            scene(&mut source, 0);
            let mut edit = |value: &str| {
                source
                    .workspace
                    .apply(Command::Set {
                        field: PURPOSE.into(),
                        value: value.into(),
                    })
                    .unwrap();
                let original = source.workspace.preview().unwrap();
                fs::write(&input, &original).unwrap();
                original
            };
            for link in [
                "![Рисунок](%2e%2e/logo.png)",
                "![Рисунок](https://example.org/logo.png)",
                "![Рисунок](нет.png)",
                "![Рисунок](повреждён.png)",
            ] {
                fs::write(dir.path().join("повреждён.png"), b"\x89PNG\r\n\x1a\n").unwrap();
                edit(link);
                assert!(Workspace::import_bundle(&input).is_err());
                assert!(!Path::new("docs/ST-001.md").exists());
            }
            let original = edit("![Первая схема](Схемы/датчик%201.png)\n\n![Вторая схема](Я.png)");
            fs::create_dir(dir.path().join("Схемы")).unwrap();
            fs::write(dir.path().join(nested), png).unwrap();
            fs::write(dir.path().join("Я.png"), png).unwrap();
            fs::create_dir_all("docs").unwrap();
            fs::write("docs/Я.png", b"private").unwrap();
            assert!(Workspace::import_bundle(&input).is_err());
            assert_eq!(fs::read("docs/Я.png").unwrap(), b"private");
            assert!(!Path::new("docs").join(nested).exists());
            // Simulate retry after one complete image, but before Markdown.
            fs::write("docs/Я.png", png).unwrap();
            click(&mut rt, "file");
            click(&mut rt, "pick-bundle");
            rt.resolve_file_dialog(Some(input.clone())).unwrap();
            settle(&mut rt);
            until(&mut rt, |s| s.job.is_none());
            assert_eq!(
                rt.state.workspace.path(),
                Some("docs/ST-001.md"),
                "{:?}",
                rt.state.message
            );
            assert_eq!(fs::read_to_string("docs/ST-001.md").unwrap(), original);
            assert_eq!(fs::read(Path::new("docs").join(nested)).unwrap(), png);
            assert!(Workspace::import_bundle(&input).is_err());
            fill(&mut rt, TITLE, "Правка локальной копии");
            key(&mut rt, Key::Command('s'));
            until(&mut rt, |s| s.job.is_none());
            assert!(!rt.state.dirty(), "{:?}", rt.state.message);
            assert_eq!(fs::read_to_string(input).unwrap(), original);
            fs::remove_dir_all(dir.path().join("Схемы")).unwrap();
            let (word, _) = rt.state.workspace.export_form().unwrap();
            assert_eq!(
                fs::read(Path::new(&word).parent().unwrap().join(nested)).unwrap(),
                png
            );
            assert!(fs::read(word).unwrap().starts_with(b"PK"));
        },
    );
}

#[test]
fn table_shortcuts_and_short_preview_copy() {
    isolated("table_shortcuts_and_short_preview_copy", || {
        let mut ws = Workspace::default();
        ws.create("Код-001").unwrap();
        ws.save().unwrap();
        let mut rt = runtime();
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);
        tab(&mut rt, 2);
        rt.update(|_, tx| tx.focus("saved", true));
        settle(&mut rt);
        key(&mut rt, Key::Home);
        key(&mut rt, Key::Command('c'));
        assert_eq!(board.text().as_deref().map(String::as_str), Some("Код-001"));
        rt.key(KeyEvent {
            key: Key::Function(10),
            mods: Mods {
                shift: true,
                ..Default::default()
            },
        });
        settle(&mut rt);
        assert!(rt.state.files.menu.is_some());
        key(&mut rt, Key::Escape);
        assert!(rt.state.files.menu.is_none());
        key(&mut rt, Key::ContextMenu);
        assert!(rt.state.files.menu.is_some());
        key(&mut rt, Key::Escape);
        tab(&mut rt, 3);
        click(&mut rt, "copy-all");
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some(rt.state.preview.text.as_str())
        );
    });
}

#[test]
fn malformed_catalog_does_not_replace_valid_preferences() {
    isolated(
        "malformed_catalog_does_not_replace_valid_preferences",
        || {
            let mut settings = document_io::settings::load().unwrap();
            settings.author = "Автор".into();
            let current = settings.save().unwrap();
            let path = ".rdgen-state/settings.json";
            let bytes = fs::read(path).unwrap();
            fs::create_dir_all("другие/подразделения").unwrap();
            fs::write("другие/подразделения/RD.md", "Не карточка").unwrap();
            let mut invalid = current.clone();
            invalid.references = "другие".into();
            assert!(invalid.save().is_err());
            let mut invalid = current;
            fs::write("другие/T_А.md", "---\ndoc_type: ST\n---\n").unwrap();
            fs::write("другие/T_Б.md", "---\ndoc_type: ST\n---\n").unwrap();
            invalid.factory = "другие".into();
            assert!(invalid.save().is_err());
            assert_eq!(fs::read(path).unwrap(), bytes);
            assert_eq!(document_io::settings::load().unwrap().author, "Автор");
        },
    );
}

#[test]
fn save_as_uses_listed_version_and_rejects_late_disk_changes() {
    isolated(
        "save_as_uses_listed_version_and_rejects_late_disk_changes",
        || {
            let mut source = State::default();
            scene(&mut source, 0);
            let path = source.workspace.save().unwrap();
            let mut rt = runtime();
            fill(&mut rt, TITLE, "Несохранённая форма");
            tab(&mut rt, 2);
            let dir = tempfile::tempdir().unwrap();
            for changed in [false, true] {
                rt.update(|_, tx| tx.focus("saved", true));
                settle(&mut rt);
                key(&mut rt, Key::Home);
                key(&mut rt, Key::ContextMenu);
                let [x, y, w, h] = rt
                    .elements()
                    .into_iter()
                    .find(|e| e.text.as_deref() == Some("Сохранить DOCX как…"))
                    .expect("listed DOCX export action")
                    .rect;
                let (x, y) = (x + w * 0.5, y + h * 0.5);
                rt.pointer_move(x, y);
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                settle(&mut rt);
                assert!(rt.file_dialog().is_some());
                let target = dir.path().join(format!("копия-{changed}.docx"));
                if changed {
                    fs::write(&path, "Внешняя правка").unwrap();
                }
                rt.resolve_file_dialog(Some(target.clone())).unwrap();
                settle(&mut rt);
                until(&mut rt, |s| s.job.is_none());
                assert_eq!(rt.state.workspace.document().title(), "Несохранённая форма");
                assert!(rt.state.workspace.dirty());
                if changed {
                    assert!(rt.state.message.is_err());
                    assert!(!target.exists());
                    assert_eq!(fs::read_to_string(&path).unwrap(), "Внешняя правка");
                } else {
                    assert!(fs::read(&target).unwrap().starts_with(b"PK"));
                    assert!(matches!(rt.state.dialog, Some(dialogs::Sheet::Release)));
                    click(&mut rt, "sheet-ok");
                }
            }
        },
    );
}

#[test]
fn template_dialog_applies_generated_code_to_each_type() {
    isolated(
        "template_dialog_applies_generated_code_to_each_type",
        || {
            for &kind in document_core::TYPES {
                let mut rt = runtime();
                click(&mut rt, "file");
                click(&mut rt, "pick-template");
                until(&mut rt, |s| {
                    !s.read.is_busy() && !s.config.loading.is_busy()
                });
                click(&mut rt, &format!("template-{kind}"));
                let id = rt.state.files.code.text.clone();
                click(&mut rt, "new");
                until(&mut rt, |s| s.job.is_none());
                assert_eq!(rt.state.workspace.document().doc_type(), kind);
                assert!(!id.is_empty());
                assert_eq!(rt.state.workspace.document().doc_id(), id);
                assert!(rt.state.automatic_code, "{kind}");
                assert!(rt.state.workspace.document().title().is_empty());
            }
        },
    );
}
