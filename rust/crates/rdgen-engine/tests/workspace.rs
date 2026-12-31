#![cfg(feature = "test-driver")]
//! Run each form session in a child so tests never change the runner's cwd.
use document_core::Command;
use document_io::workspace::Workspace;
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command as Process, Stdio};

const RELEASE: &str = include_str!("../../../../Migration/fixtures/release.json");

fn isolated(name: &str, check: fn()) {
    if std::env::var("RDGEN_ISOLATED_TEST").as_deref() == Ok(name) {
        assert_eq!(fs::read_dir(".").unwrap().count(), 0);
        check();
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let status = Process::new(std::env::current_exe().unwrap())
        .current_dir(dir.path())
        .env("RDGEN_ISOLATED_TEST", name)
        .args(["--exact", name, "--nocapture"])
        .status()
        .unwrap();
    assert!(status.success());
}

fn cli(job: &Value) -> Value {
    let mut child = Process::new(env!("CARGO_BIN_EXE_rdgen-probe"))
        .args(["run", "--request", "-", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(job.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(output.status.success(), "{result}");
    result
}

fn fill(job: &Value) -> Workspace {
    let mut form = Workspace::default();
    assert!(!form.validate().is_empty());
    assert!(form.list().unwrap().is_empty());
    assert!(!Path::new("out").exists());
    for operation in job["ops"].as_array().unwrap() {
        form.apply(serde_json::from_value(operation.clone()).unwrap())
            .unwrap();
    }
    assert!(form.validate().is_empty());
    form
}

fn assert_pair(path: &str, cli: &Value) {
    for ext in ["md", "docx"] {
        let gui = fs::read(Path::new(path).with_extension(ext)).unwrap();
        let other = fs::read(cli["files"][ext]["path"].as_str().unwrap()).unwrap();
        assert_eq!(storage::digest(&gui), storage::digest(&other));
    }
}

#[test]
fn incomplete_word_is_a_draft_and_release_still_requires_real_values() {
    isolated(
        "incomplete_word_is_a_draft_and_release_still_requires_real_values",
        || {
            let mut form = Workspace::default();
            let missing = form.validate();
            assert!(missing.iter().any(|field| field == "meta.title"));
            let copy = std::env::current_dir().unwrap().join("Черновик.docx");
            assert!(form.export_copy(&copy, true).unwrap());
            assert!(!Path::new("out").exists());
            let export = form.export_word().unwrap();
            assert!(export.draft);
            let word = export.path;
            assert!(word.starts_with("out/draft-"));
            let dir = Path::new(&word).parent().unwrap();
            let manifest: Value =
                serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
            assert_eq!(manifest["missing"], json!(missing));
            let text = fs::read_to_string(Path::new(&word).with_extension("md")).unwrap();
            for hint in [
                "Полное название документа",
                "Опишите цель документа",
                "ФИО утверждающего",
            ] {
                assert!(text.contains(hint), "{hint}");
            }
            let bytes = fs::read(&word).unwrap();
            assert_eq!(bytes, fs::read(copy).unwrap());
            let saved = form.save().unwrap();
            assert_eq!(fs::read_to_string(&saved).unwrap(), text);
            assert!(form.document().title().is_empty());
            assert!(form.document().change_log().is_empty());
            assert_eq!(form.validate(), missing);
            let (reopened, _) = form.export_saved(&saved).unwrap();
            assert!(reopened.starts_with("out/draft-"));
            assert_eq!(bytes, fs::read(reopened).unwrap());
            let profile = document_io::template().unwrap();
            assert!(matches!(
                document_io::prepare(
                    "strict",
                    String::new(),
                    form.document(),
                    None,
                    &profile,
                    document_io::Target::Release("out/strict")
                ),
                Err(document_io::Error::Missing(_))
            ));
            assert!(!Path::new("out/strict").exists());
        },
    );
}

#[test]
fn same_release_and_six_edits() {
    isolated("same_release_and_six_edits", || {
        let job: Value = serde_json::from_str(RELEASE).unwrap();
        let mut form = fill(&job);
        let copy = std::env::current_dir().unwrap().join("Копия.docx");
        assert!(!form.export_copy(&copy, true).unwrap());
        assert!(!Path::new("out").exists());
        assert!(form.export_copy(&copy, true).is_err());
        let original = cli(&job);
        let release = form.export_word().unwrap();
        assert!(release.synthetic);
        assert!(!release.draft);
        let first = release.path;
        assert!(first.starts_with("out/gui-"));
        assert_pair(&first, &original);
        assert_eq!(fs::read(copy).unwrap(), fs::read(&first).unwrap());
        assert!(form.dirty());
        let path = form.save().unwrap();
        assert_eq!(path, "docs/ST-001.md");
        assert!(!form.dirty());
        assert_eq!(form.list().unwrap()[0].path, path);
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes, form.preview().unwrap().as_bytes());
        let edits = json!([
            {"op":"set","field":"meta.title","value":"Вторая редакция"},
            {"op":"set","field":"body.purpose","value":"Новая цель."},
            {"op":"set","field":"body.scope","value":"Вторая область."},
            {"op":"add","field":"body.terms","value":{"term":"ТЗ","definition":"Техническое задание"}},
            {"op":"add","field":"body.sections","parent_id":"s4","value":{"title":"Проверка","body":"Дважды."}},
            {"op":"revision.append","value":{"author":"Автор","date":"28.12.2026","reviewer":"Эксперт","description":"Изменение"}}
        ]);
        let edited = cli(
            &json!({"v":1,"request_id":"six","source":{"file":path,"if_match":original["etag"]},
            "ops":edits,"output":{"mode":"release","dir":"out/six","formats":["md","docx"]}}),
        );
        for operation in edits.as_array().unwrap() {
            form.apply(serde_json::from_value(operation.clone()).unwrap())
                .unwrap();
        }
        let worker = form.clone();
        let (saved, _) = form.export_saved(&path).unwrap();
        assert_pair(&saved, &original);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(form.dirty());
        form.apply(Command::Set {
            field: "meta.title".into(),
            value: json!("Правка во время экспорта"),
        })
        .unwrap();
        assert_pair(&worker.export_form().unwrap().0, &edited);
        assert_eq!(form.document().title(), "Правка во время экспорта");
        assert!(form.dirty());
        form.save().unwrap();
        assert!(!form.dirty());
        let mut reopened = Workspace::default();
        reopened.open(&path).unwrap();
        assert_eq!(reopened.document(), form.document());
        assert!(
            fs::read_dir(".rdgen-state").unwrap().flatten().any(|e| e
                .file_name()
                .to_string_lossy()
                .ends_with(".before.md")
                && fs::read(e.path()).unwrap() == bytes)
        );
    });
}

#[test]
fn conflicts_keep_the_form_and_the_original() {
    isolated("conflicts_keep_the_form_and_the_original", || {
        let mut form = fill(&serde_json::from_str(RELEASE).unwrap());
        let path = form.save().unwrap();
        let original = fs::read(&path).unwrap();
        assert!(form.create("../escape").is_err());
        assert!(form.create("ST-001").is_err());
        let mut duplicate = Workspace::default();
        assert!(duplicate.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        form.apply(Command::Set {
            field: "body.purpose".into(),
            value: json!("Новая цель"),
        })
        .unwrap();
        fs::write(&path, "Внешняя правка").unwrap();
        assert!(form.save().is_err());
        assert!(form.export_form().is_err());
        let copy = std::env::current_dir().unwrap().join("Конфликт.docx");
        assert!(form.export_copy(&copy, true).is_err());
        assert!(!copy.exists());
        assert!(form.open(&path).is_err());
        assert!(form.export_saved(&path).is_err());
        assert!(form.dirty());
        assert_eq!(form.document().purpose(), "Новая цель");
        assert_eq!(fs::read_to_string(&path).unwrap(), "Внешняя правка");
        fs::write(&path, &original).unwrap();
        fs::create_dir("docs/_шаблоны").unwrap();
        fs::write("docs/_шаблоны/T_Стандарт.md", "broken").unwrap();
        assert!(form.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(form.dirty());
        form.create("ST-002").unwrap();
        assert_eq!(form.save().unwrap(), "docs/ST-002.md");
        assert!(form.export_form().is_err());
    });
}

#[test]
fn trash_checks_the_version_and_preserves_every_byte() {
    isolated("trash_checks_the_version_and_preserves_every_byte", || {
        let mut form = fill(&serde_json::from_str(RELEASE).unwrap());
        let path = form.save().unwrap();
        let other = Workspace::default();
        let row = form.list().unwrap().remove(0);
        assert!(form.trash(&row).is_err());
        let changed = fs::read_to_string(&path)
            .unwrap()
            .replace("Проверка комплекта документации", "Внешний редактор");
        fs::write(&path, &changed).unwrap();
        assert!(other.trash(&row).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
        let fresh = other.list().unwrap().remove(0);
        let msg = other.trash(&fresh).unwrap();
        let copy = msg
            .strip_prefix("Для восстановления верните в docs файл ")
            .unwrap();
        assert!(!Path::new(&path).exists());
        assert_eq!(fs::read_to_string(copy).unwrap(), changed);
        assert!(other.trash(&fresh).is_err());
        fs::rename(copy, &path).unwrap();
        assert_eq!(other.list().unwrap()[0].title, "Внешний редактор");
    });
}

#[test]
fn selection_binds_mixed_case_markdown_to_the_listed_bytes() {
    isolated(
        "selection_binds_mixed_case_markdown_to_the_listed_bytes",
        || {
            let mut current = fill(&serde_json::from_str(RELEASE).unwrap());
            let path = "docs/ST-001.MD";
            let initial = current.save().unwrap();
            fs::rename(initial, "docs/temp.md").unwrap();
            fs::rename("docs/temp.md", path).unwrap();
            let listed = current.list().unwrap().remove(0);
            assert_eq!(listed.path, path);
            let mut selected = Workspace::from_selection(&listed).unwrap();
            assert_eq!(
                Workspace::recover(selected.checkpoint()).unwrap().path(),
                Some(path)
            );
            selected
                .apply(Command::Set {
                    field: "meta.title".into(),
                    value: json!("Правка в другом окне"),
                })
                .unwrap();
            assert_eq!(selected.save().unwrap(), path);
            assert!(Workspace::from_selection(&listed).is_err_and(|e| e.contains("F5")));
            let fresh = selected.list().unwrap().remove(0);
            assert_eq!(
                Workspace::from_selection(&fresh).unwrap().document(),
                selected.document()
            );
            let other = Workspace::default();
            other.trash(&fresh).unwrap();
            assert!(Workspace::from_selection(&fresh).is_err_and(|e| e.contains("F5")));
            // A missing active file cannot block moving a different document.
            let mut second = Workspace::default();
            second.create("ST-002").unwrap();
            let second_path = second.save().unwrap();
            let entry = selected.list().unwrap().remove(0);
            selected.trash(&entry).unwrap();
            assert!(!Path::new(&second_path).exists());
        },
    );
}

#[test]
fn restoring_an_external_edit_never_replaces_a_newer_file() {
    isolated(
        "restoring_an_external_edit_never_replaces_a_newer_file",
        || {
            let writer = storage::Writer::acquire().unwrap();
            let path = "docs/Исходник.Md";
            writer
                .create_markdown(path, b"more recent external edit")
                .unwrap();
            assert!(writer.create_markdown(path, b"moved copy").is_err());
            assert_eq!(storage::source(path).unwrap(), b"more recent external edit");
            assert!(writer.create_markdown("docs/../other.md", b"").is_err());
            assert!(writer.create_markdown("docs/other.txt", b"").is_err());
        },
    );
}
