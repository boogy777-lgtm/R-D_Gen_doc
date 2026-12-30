use super::*;

const IMAGE: &[u8] = include_bytes!("../../../../../Assets/Burservis_B.png");
fn rich() -> Value {
    serde_json::from_str(include_str!(
        "../../../../../Migration/fixtures/rich-release.json"
    ))
    .unwrap()
}

#[test]
fn export_copies_and_verifies_relative_images_and_reopens_a_portable_release() {
    let root = tempdir().unwrap();
    let dir = root.path();
    fs::create_dir_all(dir.join("docs/media")).unwrap();
    let source = dir.join("docs/media/Burservis_B.png");
    fs::write(&source, IMAGE).unwrap();
    let mut job = rich();
    let result = run(dir, &job, 0);
    let path = result["files"]["md"]["path"].as_str().unwrap();
    let copied = dir.join("out/ST-IMG-r1/media/Burservis_B.png");
    assert_eq!(fs::read(&copied).unwrap(), IMAGE);
    fs::remove_file(source).unwrap();
    assert_eq!(status(dir, &job, 0), result);
    let inspected = call(dir, &["inspect", "--input", path], &Value::Null, 0);
    job["source"] = json!({"file":path,"if_match":inspected["etag"]});
    job["request_id"] = json!("ST-IMG-reopened");
    job["output"]["dir"] = json!("out/ST-IMG-r2");
    job["ops"] = json!([{"op":"set","field":"meta.title","value":"Второй выпуск"}]);
    run(dir, &job, 0);
    assert_eq!(
        fs::read(dir.join("out/ST-IMG-r2/media/Burservis_B.png")).unwrap(),
        IMAGE
    );
    fs::write(copied, b"changed").unwrap();
    assert_eq!(
        status(dir, &rich(), 4)["errors"][0]["code"],
        "INTEGRITY_ERROR"
    );
}

#[test]
fn external_images_and_traversal_are_rejected_before_publication() {
    for dest in [
        "../secret.png",
        "%2e%2e/secret.png",
        "/x.png",
        "https://example.org/photo.png",
        "file:///x.png",
        "broken.png",
    ] {
        let root = tempdir().unwrap();
        let dir = root.path();
        fs::create_dir_all(dir.join("docs")).unwrap();
        fs::write(dir.join("secret.png"), IMAGE).unwrap();
        fs::write(dir.join("docs/broken.png"), b"broken").unwrap();
        let mut job = release();
        job["ops"][3]["value"] = json!(format!("![Тест]({dest})"));
        assert_eq!(run(dir, &job, 5)["errors"][0]["code"], "WORD_EXPORT");
        assert!(!dir.join("out").exists());
    }
}

#[test]
fn shield_changes_invalidate_an_inspected_profile() {
    let root = tempdir().unwrap();
    let dir = root.path();
    fs::create_dir_all(dir.join("docs/_шаблоны/_shields")).unwrap();
    let shield = dir.join("docs/_шаблоны/_shields/Shield_ST.md");
    fs::write(&shield, "> [!shield] Текст").unwrap();
    fs::write(
        dir.join("docs/_шаблоны/T_Стандарт.md"),
        "---\ndoc_type: ST\n---\n<% tp.file.include(\"[[Shield_ST]]\") %>",
    )
    .unwrap();
    let path = "docs/ST-001.md";
    fs::write(
        dir.join(path),
        include_bytes!("../../../../../Migration/fixtures/reference/ST-001.md"),
    )
    .unwrap();
    let inspect = || call(dir, &["inspect", "--input", path], &Value::Null, 0);
    let mut job = release();
    job["source"] = json!({"file":path,"if_match":inspect()["etag"]});
    job["ops"] = json!([{"op":"set","field":"body.purpose","value":"> [!shield] Текст"}]);
    fs::write(&shield, "> [!shield] Исправлено").unwrap();
    run(dir, &job, 4);
    assert!(!dir.join("out").exists());
    job["source"]["if_match"] = inspect()["etag"].clone();
    assert_eq!(run(dir, &job, 0)["template"], "docs/_шаблоны/T_Стандарт.md");
}

#[test]
fn markdown_drafts_copy_existing_media_and_allow_unfinished_image_references() {
    let root = tempdir().unwrap();
    let dir = root.path();
    fs::create_dir_all(dir.join("docs/media")).unwrap();
    fs::write(dir.join("docs/media/Burservis_B.png"), IMAGE).unwrap();
    let mut job = rich();
    job["output"] = json!({"mode":"draft", "dir":"out/draft", "formats":["md"]});
    job["ops"][3]["value"] = json!("![Будет позже](media/missing.png)");
    let result = run(dir, &job, 0);
    assert_eq!(
        fs::read(dir.join("out/draft/media/Burservis_B.png")).unwrap(),
        IMAGE
    );
    let path = result["files"]["md"]["path"].as_str().unwrap();
    let text = fs::read_to_string(dir.join(path)).unwrap();
    assert!(text.contains("media/missing.png"));
    assert!(!dir.join("out/draft/media/missing.png").exists());
    fs::remove_file(dir.join("docs/media/Burservis_B.png")).unwrap();
    let tag = call(dir, &["inspect", "--input", path], &Value::Null, 0);
    job = rich();
    job["request_id"] = json!("release-from-draft");
    job["source"] = json!({"file":path,"if_match":tag["etag"]});
    job["ops"] = json!([{"op":"set","field":"body.purpose","value":"Окончательный текст."}]);
    run(dir, &job, 0);
    assert_eq!(
        fs::read(dir.join("out/ST-IMG-r1/media/Burservis_B.png")).unwrap(),
        IMAGE
    );
}
