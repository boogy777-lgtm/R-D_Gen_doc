mod acceptance;
mod parity;
mod sessions;
mod timing;
use super::*;
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

fn runtime() -> Runtime<State> {
    let mut rt = app().headless_runtime((900., 600.), Env::new(false, 1.));
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.);
    rt.settle_all();
    rt.frame(1. / 60.);
}

fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        mods: Mods {
            cmd: matches!(key, Key::Command(_)),
            ..Mods::default()
        },
        key,
    });
    settle(rt);
}

fn click(rt: &mut Runtime<State>, id: &str) {
    let (x, y) = rt.find(id).unwrap_or_else(|| panic!("missing {id}"));
    assert!(
        (0.0..900.).contains(&x) && (0.0..600.).contains(&y),
        "{id} at {x},{y}"
    );
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

fn fill(rt: &mut Runtime<State>, id: &str, value: &str) {
    click(rt, &format!("field-{id}"));
    if !rt.state.inputs[id].text.is_empty() {
        key(rt, Key::Command('a'));
    }
    key(rt, Key::Text(value.into()));
    assert_eq!(rt.state.inputs[id].text, value, "{id}");
}

fn navigate(rt: &mut Runtime<State>, arrow: Key, id: &str) {
    rt.focus_by_role("tree", "Разделы");
    settle(rt);
    key(rt, arrow);
    assert_eq!(rt.state.active, id);
}

fn tab(rt: &mut Runtime<State>, index: usize) {
    rt.update(|s, _| s.set_tab(index));
    settle(rt);
    if rt.state.read.is_busy() {
        let start = Instant::now();
        while rt.state.read.is_busy() {
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::yield_now();
            rt.frame(1. / 60.);
        }
        settle(rt);
    }
}

#[test]
fn pending_term_and_invalid_heading_block_publishing_and_closing() {
    let mut rt = runtime();
    navigate(&mut rt, Key::Down, SCOPE);
    navigate(&mut rt, Key::Down, TERMS);
    fill(&mut rt, "term", "АСУ ТП");
    click(&mut rt, "export-form");
    assert!(rt.state.job.is_none());
    assert!(rt.state.message.is_err());
    assert_eq!(rt.request_close(), CloseResponse::Defer);
    settle(&mut rt);
    key(&mut rt, Key::Escape);
    assert!(rt.state.pending.is_none());
    assert_eq!(rt.state.inputs["term"].text, "АСУ ТП");
    fill(&mut rt, "definition", "Система управления");
    click(&mut rt, "append");
    assert_eq!(rt.state.workspace.document().terms().len(), 1);
    navigate(&mut rt, Key::Down, "s4");
    fill(&mut rt, "s4.title", " ");
    assert!(rt.state.ready().is_err());
    tab(&mut rt, 3);
    assert!(rt.state.preview.text.is_empty());
    assert!(rt.state.message.is_err());
    tab(&mut rt, 0);
    fill(&mut rt, "s4.title", "Проверка");
    assert!(rt.state.ready().is_ok());
    tab(&mut rt, 3);
    assert!(rt.state.preview.text.contains("Проверка"));
    assert!(rt.state.preview.text.contains("АСУ ТП"));
    let preview = rt.state.preview.text.clone();
    click(&mut rt, "preview");
    key(&mut rt, Key::Text("Правка".into()));
    assert_eq!(preview, rt.state.preview.text);
}

#[test]
fn fifth_level_disables_add_child() {
    let mut rt = runtime();
    navigate(&mut rt, Key::Down, SCOPE);
    navigate(&mut rt, Key::Down, TERMS);
    navigate(&mut rt, Key::Down, "s4");
    for id in ["s4.1", "s4.1.1", "s4.1.1.1", "s4.1.1.1.1", "s4.1.1.1.1"] {
        click(&mut rt, "add-child");
        assert_eq!(rt.state.active, id);
    }
    assert_eq!(rt.state.workspace.document().sections().len(), 9);
}

fn finish(rt: &mut Runtime<State>, compare_saved: bool) -> String {
    let until = Instant::now() + Duration::from_secs(30);
    while rt.state.job.is_some() {
        assert!(Instant::now() < until, "worker did not return");
        std::thread::sleep(Duration::from_millis(5));
        settle(rt);
    }
    let status = rt.state.message.as_ref().unwrap();
    let path = Path::new(status.strip_prefix("Встроенный профиль · ").unwrap());
    assert!(fs::read(path).unwrap().starts_with(b"PK"));
    if compare_saved && let Some(reference) = std::env::var_os("RDGEN_RELEASE") {
        use sha2::{Digest, Sha256};
        for ext in ["md", "docx"] {
            let from_gui = fs::read(path.with_extension(ext)).unwrap();
            let from_cli = fs::read(Path::new(&reference).join(format!("ST-001.{ext}"))).unwrap();
            assert_eq!(
                Sha256::digest(from_gui),
                Sha256::digest(from_cli),
                "{ext} differs from CLI"
            );
        }
    }
    fs::read_to_string(path.with_extension("md")).unwrap()
}

#[test]
fn rune_releases_form_and_saved_file_separately() {
    // Process isolation keeps the global CWD of parallel tests unchanged.
    let marker = "RDGEN_RUNE_TEST_DIR";
    if let Some(dir) = std::env::var_os(marker) {
        assert_eq!(
            std::env::current_dir().unwrap().canonicalize().unwrap(),
            Path::new(&dir).canonicalize().unwrap()
        );
        assert!(!Path::new("docs").exists());
    } else {
        let temp = tempfile::tempdir().unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .current_dir(temp.path())
            .env(marker, temp.path())
            .args([
                "--exact",
                "desktop::tests::rune_releases_form_and_saved_file_separately",
                "--nocapture",
            ])
            .status()
            .unwrap();
        assert!(result.success());
        assert!(temp.path().join("docs/ST-001.md").is_file());
        return;
    }
    let mut rt = runtime();
    fill(&mut rt, TITLE, "Проверка комплекта документации");
    fill(
        &mut rt,
        PURPOSE,
        "Проверить комплектность перед передачей документации.",
    );
    navigate(&mut rt, Key::Down, SCOPE);
    fill(&mut rt, SCOPE, "Комплекты проектной документации.");
    navigate(&mut rt, Key::Down, TERMS);
    fill(&mut rt, "term", "ЛРИ");
    fill(&mut rt, "definition", "Лист регистрации изменений");
    click(&mut rt, "append");
    navigate(&mut rt, Key::Down, "s4");
    click(&mut rt, "add-child");
    fill(&mut rt, "s4.1.title", "Сверка");
    fill(
        &mut rt,
        "s4.1.body",
        "Сверить состав комплекта с ведомостью.",
    );
    navigate(&mut rt, Key::End, LOG);
    fill(&mut rt, "date", "27.12.2026");
    fill(&mut rt, "author", "Автор стенда");
    fill(&mut rt, "reviewer", "Проверяющий стенда");
    fill(&mut rt, "description", "Первый выпуск");
    click(&mut rt, "append");
    tab(&mut rt, 1);
    fill(&mut rt, "meta.approver", "Утверждающий стенда");
    fill(&mut rt, "meta.protocol", "TEST-001");
    click(&mut rt, "validate");
    until(&mut rt, |s| s.job.is_none());
    assert!(rt.state.message.is_ok(), "{:?}", rt.state.message);
    click(&mut rt, "save");
    until(&mut rt, |s| s.job.is_none());
    assert!(!rt.state.dirty(), "{:?}", rt.state.message);
    let original = fs::read_to_string("docs/ST-001.md").unwrap();
    assert!(original.contains("4.1 Сверка"));
    tab(&mut rt, 0);
    fill(&mut rt, TITLE, "Несохранённая версия");
    key(&mut rt, Key::Command('e'));
    let exported = finish(&mut rt, false);
    assert!(exported.contains("Несохранённая версия"));
    click(&mut rt, "release");
    assert!(matches!(rt.state.dialog, Some(dialogs::Sheet::Release)));
    click(&mut rt, "copy-release");
    key(&mut rt, Key::Escape);
    assert!(rt.state.dialog.is_none());
    assert!(rt.state.dirty());
    tab(&mut rt, 2);
    rt.update(|_, tx| tx.focus("saved", true));
    settle(&mut rt);
    key(&mut rt, Key::Home);
    click(&mut rt, "export-saved");
    assert_eq!(finish(&mut rt, true), original);
    assert_eq!(fs::read_to_string("docs/ST-001.md").unwrap(), original);
    click(&mut rt, "open");
    assert!(rt.state.pending.is_some());
    key(&mut rt, Key::Escape);
    assert_eq!(
        rt.state.workspace.document().title(),
        "Несохранённая версия"
    );
    click(&mut rt, "open");
    click(&mut rt, "discard-confirm");
    until(&mut rt, |s| s.job.is_none());
    assert_eq!(rt.state.tab, 0);
    assert_eq!(
        rt.state.workspace.document().title(),
        "Проверка комплекта документации"
    );
    assert!(!rt.state.dirty());
    click(&mut rt, &format!("field-{TITLE}"));
    key(&mut rt, Key::Command('a'));
    key(&mut rt, Key::Backspace);
    assert!(rt.state.workspace.document().title().is_empty());
    key(&mut rt, Key::Command('e'));
    until(&mut rt, |s| s.job.is_none());
    assert!(rt.state.word_draft, "{:?}", rt.state.message);
    let path = Path::new(rt.state.release.as_ref().unwrap());
    assert!(fs::read(path).unwrap().starts_with(b"PK"));
    let md = fs::read_to_string(path.with_extension("md")).unwrap();
    assert!(md.contains("Полное название документа"));
    assert!(rt.state.dirty());
    assert_eq!(fs::read_to_string("docs/ST-001.md").unwrap(), original);
}

#[test]
fn live_vault_preserves_partial_input_and_recovers_after_conflict() {
    if std::env::var_os("RDGEN_TEST_VAULT").is_none() {
        let temp = tempfile::tempdir().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .current_dir(temp.path())
            .env("RDGEN_TEST_VAULT", temp.path())
            .args([
                "--exact",
                "desktop::tests::live_vault_preserves_partial_input_and_recovers_after_conflict",
                "--nocapture",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    assert_eq!(
        std::env::current_dir().unwrap().canonicalize().unwrap(),
        Path::new(&std::env::var_os("RDGEN_TEST_VAULT").unwrap())
            .canonicalize()
            .unwrap()
    );
    fn wait(rt: &mut Runtime<State>, check: impl Fn(&references::References) -> bool) {
        let until = Instant::now() + Duration::from_secs(12);
        while !check(&rt.state.references) {
            assert!(
                Instant::now() < until,
                "catalog timed out: {:?}",
                rt.state.references.error
            );
            std::thread::sleep(Duration::from_millis(25));
            settle(rt);
        }
    }
    let mut rt = runtime();
    wait(&mut rt, |r| r.pending > 0);
    assert!(!Path::new("docs").exists());
    assert_eq!(rt.state.references.rows["departments"].len(), 45);
    tab(&mut rt, 1);
    click(&mut rt, "catalog-sync");
    wait(&mut rt, |r| r.pending == 0);
    click(&mut rt, "pick-meta.status-trigger");
    assert_eq!(rt.state.references.open, Some("meta.status"));
    key(&mut rt, Key::Home);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.workspace.document().meta("status"), "архив");
    tab(&mut rt, 0);
    navigate(&mut rt, Key::Down, SCOPE);
    navigate(&mut rt, Key::Down, TERMS);
    fill(&mut rt, "term", "Черновик");
    let path = Path::new("docs/_справочники/типы_документов/test-card.md");
    fs::write(path, "---\ndoc_type: ST\n---\n").unwrap();
    wait(&mut rt, |r| r.error.is_some());
    assert_eq!(rt.state.references.rows["types"].len(), 34);
    fs::write(path, "---\ndoc_type: AUTO\nlabel: Автоматизация\n---\n").unwrap();
    fs::remove_file("docs/_справочники/статусы/архив.md").unwrap();
    wait(&mut rt, |r| {
        r.error.is_none() && r.rows["types"].len() == 35 && r.rows["statuses"].len() == 4
    });
    assert_eq!(rt.state.inputs["meta.status"].text, "архив");
    assert_eq!(rt.state.workspace.document().meta("status"), "архив");
    assert_eq!(rt.state.inputs["term"].text, "Черновик");
    key(&mut rt, Key::Text(" АСУ".into()));
    assert_eq!(rt.state.inputs["term"].text, "Черновик АСУ");
    assert!(rt.state.ready().is_err());
}

fn with_drafts() -> Runtime<State> {
    let mut rt = app()
        .with_state(State {
            startup: Some(Ok(())),
            ..State::default()
        })
        .headless_runtime_with_on_ready((900., 600.), Env::new(false, 1.));
    until(&mut rt, |s| !matches!(s.startup, Some(Ok(()))));
    assert_eq!(rt.state.startup, None);
    assert!(Path::new("docs/documents.base").is_file());
    assert!(Path::new(bootstrap::RECOVERY).is_file());
    rt
}

fn until(rt: &mut Runtime<State>, done: impl Fn(&State) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done(&rt.state) {
        assert!(Instant::now() < end, "{:?}", rt.state.message);
        std::thread::sleep(Duration::from_millis(10));
        rt.frame(1. / 60.);
    }
    settle(rt);
}

#[test]
fn autosave_restores_tree_invalid_input_and_checks_source_version() {
    let marker = "RDGEN_AUTOSAVE_TEST";
    if std::env::var_os(marker).is_none() {
        let dir = tempfile::tempdir().unwrap();
        let process = std::process::Command::new(std::env::current_exe().unwrap())
            .current_dir(dir.path())
            .env(marker, "1")
            .args([
                "--exact",
                "desktop::tests::autosave_restores_tree_invalid_input_and_checks_source_version",
                "--nocapture",
            ])
            .status()
            .unwrap();
        assert!(process.success());
        return;
    }
    let mut rt = with_drafts();
    fill(&mut rt, TITLE, "Оригинал");
    click(&mut rt, "save");
    until(&mut rt, |s| s.job.is_none());
    assert!(!rt.state.dirty(), "{:?}", rt.state.message);
    navigate(&mut rt, Key::Down, SCOPE);
    navigate(&mut rt, Key::Down, TERMS);
    fill(&mut rt, "term", "Незаконченный термин");
    navigate(&mut rt, Key::Down, "s4");
    click(&mut rt, "add-child");
    fill(&mut rt, "s4.1.title", " ");
    fill(&mut rt, "s4.1.body", "Незавершённое описание");
    fill(&mut rt, TITLE, "Изменённый заголовок");
    until(&mut rt, |s| s.drafts.status == "Черновик сохранён");
    drop(rt);
    let path = Path::new("docs/ST-001.md");
    let modified = fs::read_to_string(path)
        .unwrap()
        .replace("Оригинал", "Внешний редактор");
    fs::write(path, &modified).unwrap();
    let mut rt = with_drafts();
    until(&mut rt, |s| !s.drafts.entries.is_empty());
    tab(&mut rt, 2);
    click(&mut rt, "draft-restore");
    until(&mut rt, |s| s.active == "s4.1");
    assert_eq!(rt.state.inputs["term"].text, "Незаконченный термин");
    assert_eq!(rt.state.inputs["s4.1.title"].text, " ");
    assert_eq!(rt.state.inputs["s4.1.body"].text, "Незавершённое описание");
    assert_eq!(
        rt.state.workspace.document().title(),
        "Изменённый заголовок"
    );
    assert!(rt.state.rejected.contains_key("s4.1.title"));
    fill(&mut rt, "s4.1.title", "Проверка");
    rt.update(|s, _| {
        s.inputs.insert("term".into(), TextEdit::default());
        s.changed("term");
    });
    click(&mut rt, "save");
    until(&mut rt, |s| s.job.is_none());
    assert!(rt.state.dirty());
    assert!(rt.state.message.as_ref().unwrap_err().contains("изменён"));
    assert_eq!(fs::read_to_string(path).unwrap(), modified);
    assert!(Path::new("template.db").is_file());
}

#[test]
fn rune_reads_and_exports_sqlite_draft() {
    let marker = "RDGEN_SQLITE_RUNE";
    let Some(directory) = std::env::var_os(marker) else {
        let dir = tempfile::tempdir().unwrap();
        let process = std::process::Command::new(std::env::current_exe().unwrap())
            .current_dir(dir.path())
            .env(marker, dir.path())
            .args([
                "--exact",
                "desktop::tests::rune_reads_and_exports_sqlite_draft",
                "--nocapture",
            ])
            .status()
            .unwrap();
        assert!(process.success());
        return;
    };
    let dir = Path::new(&directory);
    assert_eq!(
        dir.canonicalize().unwrap(),
        std::env::current_dir().unwrap().canonicalize().unwrap()
    );
    let file = dir.join("ST-002.md");
    fs::write(&file, include_str!("../../../draft-db/probe/ST-002.md")).unwrap();
    let source = Workspace::from_picker(&file).unwrap();
    let empty = dir.join("empty.db");
    draft_db::bootstrap(&empty).unwrap();
    draft_db::save_copy(&empty, Path::new("template.db"), source.document(), None).unwrap();
    let original = fs::read("template.db").unwrap();
    let mut rt = with_drafts();
    tab(&mut rt, 2);
    click(&mut rt, "new-id");
    key(&mut rt, Key::Text("ST-002".into()));
    click(&mut rt, "draft-import");
    until(&mut rt, |s| s.workspace.document().doc_id() == "ST-002");
    assert_eq!(rt.state.workspace.document().title(), "Проверка черновика");
    fill(&mut rt, TITLE, "Проверка Rune");
    until(&mut rt, |s| s.drafts.status == "Черновик сохранён");
    drop(rt);
    let mut rt = with_drafts();
    until(&mut rt, |s| !s.drafts.entries.is_empty());
    tab(&mut rt, 2);
    click(&mut rt, "draft-restore");
    until(&mut rt, |s| {
        s.workspace.document().title() == "Проверка Rune"
    });
    tab(&mut rt, 2);
    click(&mut rt, "draft-export");
    until(&mut rt, |s| {
        s.message
            .as_ref()
            .is_ok_and(|msg| msg.contains("Сохранена копия"))
    });
    let mut copies = fs::read_dir("out").unwrap();
    let copy = copies.next().unwrap().unwrap().path();
    assert!(copies.next().is_none());
    let saved = draft_db::load(&copy, "ST-002").unwrap().unwrap();
    assert_eq!(saved.document(), rt.state.workspace.document());
    assert_eq!(saved.document().title(), "Проверка Rune");
    assert_eq!(fs::read("template.db").unwrap(), original);
    assert!(!Path::new("docs/ST-002.md").exists());
}

#[test]
fn editor_creates_all_types_and_edits_numbered_appendices() {
    let mut rt = runtime();
    for &kind in document_core::TYPES {
        rt.update(|s, _| {
            s.workspace
                .create_typed(kind, &format!("{kind}-009"))
                .unwrap();
            s.bind();
        });
        settle(&mut rt);
        assert_eq!(rt.state.workspace.document().doc_type(), kind);
        assert!(rt.state.workspace.preview().unwrap().contains(kind));
        assert!(rt.state.tree.get("s4").is_some());
    }
    // Move to the appendix group using the keyboard. LOG remains the last item.
    navigate(&mut rt, Key::End, LOG);
    navigate(&mut rt, Key::Up, blocks::APPS);
    click(&mut rt, "add-appendix");
    fill(&mut rt, "a1.title", "Протокол измерений");
    fill(&mut rt, "a1.body", "Условия испытаний");
    click(&mut rt, "add-table");
    assert_eq!(rt.state.active, "a1.t2");
    fill(&mut rt, "a1.t2.title", "Каналы");
    fill(
        &mut rt,
        "a1.t2.body",
        "| Обозначение | Показание |\n|---|---|\n| AI-07 | 16 |",
    );
    navigate(&mut rt, Key::Up, "a1.t1");
    click(&mut rt, "remove-a1.t1");
    key(&mut rt, Key::Escape);
    assert_eq!(
        rt.state.workspace.document().snapshot().appendices[0]
            .tables
            .len(),
        2
    );
    click(&mut rt, "remove-a1.t1");
    click(&mut rt, "discard-confirm");
    assert_eq!(rt.state.active, "a1");
    assert_eq!(rt.state.inputs["a1.t1.title"].text, "Каналы");
    tab(&mut rt, 3);
    assert!(
        rt.state.preview.text.contains("### Таблица 1: Каналы"),
        "{:?}",
        rt.state.message
    );
    assert!(rt.state.preview.text.contains("AI-07"));
}

#[test]
fn rune_selects_a_type_and_preserves_a_pending_link() {
    let mut rt = runtime();
    // Avoid reading from the actual list of files during the test.
    rt.update(|s, _| s.tab = 2);
    settle(&mut rt);
    click(&mut rt, "kind-trigger");
    key(&mut rt, Key::End);
    key(&mut rt, Key::Enter);
    click(&mut rt, "new-id");
    key(&mut rt, Key::Text("Basis-009".into()));
    click(&mut rt, "new");
    until(&mut rt, |s| s.job.is_none());
    assert_eq!(rt.state.workspace.document().doc_type(), "Basis");
    navigate(&mut rt, Key::End, LOG);
    navigate(&mut rt, Key::Up, blocks::APPS);
    navigate(&mut rt, Key::Up, "body.related_documents");
    fill(&mut rt, blocks::LINK, "PM-003");
    assert!(rt.state.ready().is_err());
    click(&mut rt, "add-link");
    assert_eq!(
        rt.state.workspace.document().snapshot().related_documents,
        ["PM-003"]
    );
    assert!(rt.state.ready().is_ok());
}

#[test]
fn moving_subtrees_keeps_the_caret_rejected_edits_and_pending_rows() {
    let mut rt = runtime();
    navigate(&mut rt, Key::Down, SCOPE);
    navigate(&mut rt, Key::Down, TERMS);
    fill(&mut rt, "term", "ГОСТ");
    navigate(&mut rt, Key::Down, "s4");
    click(&mut rt, "add-child");
    fill(&mut rt, "s4.1.title", " ");
    fill(&mut rt, "s4.1.body", "Сверка");
    key(&mut rt, Key::Command('a'));
    click(&mut rt, "outdent-s4.1");
    assert_eq!(rt.state.active, "s5");
    assert_eq!(rt.state.inputs["s5.body"].selected(), "Сверка");
    assert!(rt.state.rejected.contains_key("s5.title"));
    key(&mut rt, Key::Text("Контроль".into()));
    assert_eq!(rt.state.workspace.document().sections()[1].body, "Контроль");
    click(&mut rt, "indent-s5");
    assert_eq!(rt.state.active, "s4.1");
    navigate(&mut rt, Key::Up, "s4");
    click(&mut rt, "down-s4");
    assert_eq!(rt.state.active, "s5");
    assert_eq!(rt.state.inputs["s5.1.body"].text, "Контроль");
    assert!(rt.state.rejected.contains_key("s5.1.title"));
    click(&mut rt, "remove-section");
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.active, "s5");
    click(&mut rt, "remove-section");
    click(&mut rt, "discard-confirm");
    assert_eq!(rt.state.active, "s4");
    assert!(rt.state.rejected.is_empty());
    assert_eq!(rt.state.inputs["term"].text, "ГОСТ");
    assert!(!rt.state.inputs.contains_key("s5.1.body"));
    assert_eq!(rt.state.workspace.document().sections().len(), 4);
}

#[test]
fn only_latest_log_entry_is_editable_with_a_separate_pending_row() {
    let mut rt = runtime();
    navigate(&mut rt, Key::End, LOG);
    for date in ["26.12.2026", "27.12.2026"] {
        fill(&mut rt, "date", date);
        fill(&mut rt, "author", "Иван");
        fill(&mut rt, "reviewer", "Пётр");
        fill(&mut rt, "description", "Выпуск");
        click(&mut rt, "append");
    }
    fill(&mut rt, "author", "Автор следующей редакции");
    rt.update(|_, tx| tx.focus("field-last.author", true));
    settle(&mut rt);
    key(&mut rt, Key::Command('a'));
    key(&mut rt, Key::Text("Елена".into()));
    let doc = rt.state.workspace.document();
    assert_eq!(doc.meta("author"), "Елена");
    assert_eq!(doc.change_log()[0].author, "Иван");
    assert_eq!(doc.change_log()[1].author, "Елена");
    click(&mut rt, "delete-revision");
    click(&mut rt, "discard-confirm");
    let doc = rt.state.workspace.document();
    assert_eq!(doc.change_log().len(), 1);
    assert_eq!(doc.meta("author"), "Иван");
    assert_eq!(rt.state.inputs["last.author"].text, "Иван");
    assert_eq!(rt.state.inputs["author"].text, "Автор следующей редакции");
}

#[test]
fn reordered_appendix_retains_table_input() {
    let mut rt = runtime();
    navigate(&mut rt, Key::End, LOG);
    navigate(&mut rt, Key::Up, blocks::APPS);
    click(&mut rt, "add-appendix");
    fill(&mut rt, "a1.title", "Первое");
    navigate(&mut rt, Key::Up, blocks::APPS);
    click(&mut rt, "add-appendix");
    fill(&mut rt, "a2.title", "Второе");
    click(&mut rt, "add-table");
    fill(&mut rt, "a2.t2.title", "Каналы");
    click(&mut rt, "up-a2.t2");
    assert_eq!(rt.state.active, "a2.t1");
    navigate(&mut rt, Key::Up, "a2");
    click(&mut rt, "up-a2");
    assert_eq!(rt.state.active, "a1");
    assert_eq!(rt.state.inputs["a1.t1.title"].text, "Каналы");
    assert_eq!(rt.state.inputs["a2.title"].text, "Первое");
}

#[test]
fn autosave_restores_moved_tables_selection_and_incomplete_revision() {
    let marker = "RDGEN_TABLE_RECOVERY";
    if std::env::var_os(marker).is_none() {
        let dir = tempfile::tempdir().unwrap();
        let process = std::process::Command::new(std::env::current_exe().unwrap())
            .current_dir(&dir)
            .env(marker, "1")
            .args([
                "--exact",
                "desktop::tests::autosave_restores_moved_tables_selection_and_incomplete_revision",
                "--nocapture",
            ])
            .status()
            .unwrap();
        assert!(process.success());
        return;
    }
    let mut rt = with_drafts();
    navigate(&mut rt, Key::End, LOG);
    fill(&mut rt, "description", "Незаконченная запись");
    navigate(&mut rt, Key::Up, blocks::APPS);
    click(&mut rt, "add-appendix");
    fill(&mut rt, "a1.title", "Технические данные");
    click(&mut rt, "add-table");
    fill(&mut rt, "a1.t2.title", "Сигналы");
    fill(
        &mut rt,
        "a1.t2.body",
        "| Обозначение | Показание |\n|---|---|\n| AI-07 | 16 |",
    );
    key(&mut rt, Key::Command('a'));
    click(&mut rt, "up-a1.t2");
    until(&mut rt, |s| s.drafts.status == "Черновик сохранён");
    drop(rt);
    let mut rt = with_drafts();
    until(&mut rt, |s| !s.drafts.entries.is_empty());
    tab(&mut rt, 2);
    click(&mut rt, "draft-restore");
    until(&mut rt, |s| s.active == "a1.t1");
    assert_eq!(rt.state.inputs["description"].text, "Незаконченная запись");
    assert_eq!(
        rt.state.workspace.document().snapshot().appendices[0].tables[0].title,
        "Сигналы"
    );
    assert!(rt.state.inputs["a1.t1.body"].selected().contains("AI-07"));
    key(&mut rt, Key::Text("Новый текст".into()));
    assert_eq!(rt.state.inputs["a1.t1.body"].text, "Новый текст");
}
mod interaction;
