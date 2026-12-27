//! Separate OS processes share a disposable working directory, never the user's vault.
use super::*;
use draft_db::recovery;
use std::process::Command as Child;

const DB: &str = ".rdgen-state/recovery.db";
const FILE: &str = "docs/ST-001.md";
const TWO_WINDOWS: &str = "RDGEN_TEST_WINDOW";

fn wait_for(path: &str) {
    let end = Instant::now() + Duration::from_secs(30);
    while !Path::new(path).exists() {
        assert!(Instant::now() < end, "waiting for {path}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn edit_in_window(name: &str) {
    let mut ws = Workspace::default();
    ws.open(FILE).unwrap();
    let db = Path::new(DB);
    let entry = recovery::list(db).unwrap().pop().unwrap();
    let checkpoint = serde_json::from_slice(&recovery::load(db, &entry).unwrap()).unwrap();
    let mut draft = Workspace::recover(checkpoint).unwrap();
    assert_eq!(draft.document(), ws.document());
    for model in [&mut ws, &mut draft] {
        model
            .apply(Command::Set {
                field: TITLE.into(),
                value: json!(name),
            })
            .unwrap();
    }
    fs::write(format!("{name}.ready"), "").unwrap();
    wait_for("go");
    let bytes = serde_json::to_vec(&draft.checkpoint()).unwrap();
    let (_, fork) = drafts::persist(db, "ST-001", &bytes, Some(&entry)).unwrap();
    fs::write(format!("{name}.fork"), fork.to_string()).unwrap();
    let saved = match ws.save() {
        Ok(path) => {
            assert_eq!(path, FILE);
            true
        }
        Err(msg) => {
            assert!(msg.contains("изменён"), "{msg}");
            assert!(ws.dirty());
            false
        }
    };
    fs::write(format!("{name}.saved"), saved.to_string()).unwrap();
}

#[test]
fn simultaneous_writers_keep_both_drafts_and_one_markdown() {
    if let Ok(name) = std::env::var(TWO_WINDOWS) {
        edit_in_window(&name);
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let db = root.join(DB);
    fs::create_dir(root.join(".rdgen-state")).unwrap();
    fs::create_dir(root.join("docs")).unwrap();
    let model = Workspace::default();
    fs::write(root.join(FILE), model.preview().unwrap()).unwrap();
    recovery::save(
        &db,
        None,
        "ST-001",
        &serde_json::to_vec(&model.checkpoint()).unwrap(),
    )
    .unwrap();
    let names = ["first", "second"];
    let children = names.map(|name| {
        Child::new(std::env::current_exe().unwrap())
            .current_dir(root)
            .env(TWO_WINDOWS, name)
            .args([
                "--exact",
                "desktop::tests::sessions::simultaneous_writers_keep_both_drafts_and_one_markdown",
            ])
            .spawn()
            .unwrap()
    });
    for name in names {
        wait_for(root.join(format!("{name}.ready")).to_str().unwrap());
    }
    fs::write(root.join("go"), "").unwrap();
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    let winner = |flag: &str| {
        let winners: Vec<_> = names
            .into_iter()
            .filter(|n| fs::read_to_string(root.join(format!("{n}.{flag}"))).unwrap() == "true")
            .collect();
        assert_eq!(winners.len(), 1);
        winners[0]
    };
    winner("fork");
    let md = fs::read_to_string(root.join(FILE)).unwrap();
    assert!(md.contains(winner("saved")));
    let mut titles = Vec::new();
    for entry in recovery::list(&db).unwrap() {
        let raw = recovery::load(&db, &entry).unwrap();
        let recovered = Workspace::recover(serde_json::from_slice(&raw).unwrap()).unwrap();
        titles.push(recovered.document().title().to_owned());
    }
    titles.sort();
    assert_eq!(titles, names);
}

#[test]
fn restore_two_appendices_partial_term_and_nested_sections() {
    const MARKER: &str = "RDGEN_TEST_RESTORE_COMPLEX";
    if std::env::var_os(MARKER).is_none() {
        let dir = tempfile::tempdir().unwrap();
        let status = Child::new(std::env::current_exe().unwrap())
            .current_dir(dir.path())
            .env(MARKER, "1")
            .args([
                "--exact",
                "desktop::tests::sessions::restore_two_appendices_partial_term_and_nested_sections",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let mut rt = with_drafts();
    rt.update(|s,_| {
        for parent in ["s4", "s4.1", "s4.1.1"] {
            s.workspace.apply(Command::Add {field:"body.sections".into(),parent_id:Some(parent.into()),reference:None,value:json!({"title":format!("Подраздел {parent}"),"body":"Проверка"})}).unwrap();
        }
        for i in 1..=2 {
            s.workspace.apply(Command::Add {field:blocks::APPS.into(),parent_id:None,reference:None,value:json!({"title":format!("Карта {i}"),"body":"Описание","tables":[{"title":"Входы","body":"| X | Y |\n|---|---|\n| 1 | 2 |"},{"title":"Выходы","body":format!("Строка {i}")}]})}).unwrap();
        }
        s.bind();
        s.active="a2.t2".into();
        s.tree.select(&s.active);
        s.inputs.insert("term".into(),TextEdit::new("АСУ ТП"));
        s.changed("term");
    });
    settle(&mut rt);
    fill(&mut rt, "a2.t2.body", "Незаконченная таблица");
    let expected = rt.state.workspace.document().clone();
    until(&mut rt, |s| s.drafts.status == "Черновик сохранён");
    drop(rt);
    let mut rt = with_drafts();
    until(&mut rt, |s| !s.drafts.entries.is_empty());
    tab(&mut rt, 2);
    click(&mut rt, "draft-restore");
    until(&mut rt, |s| s.active == "a2.t2");
    assert_eq!(rt.state.workspace.document(), &expected);
    assert_eq!(rt.state.inputs["term"].text, "АСУ ТП");
    assert_eq!(rt.state.inputs["a2.t2.body"].text, "Незаконченная таблица");
    assert!(rt.state.ready().is_err());
    assert!(!Path::new(FILE).exists());
    assert!(
        rt.state
            .workspace
            .preview()
            .unwrap()
            .contains("### Таблица 4: Выходы")
    );
}
