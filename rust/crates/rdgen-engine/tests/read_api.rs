#![cfg(feature = "test-driver")]
//! One isolated process per workspace. The CLI writes the fixture, the
//! library reads it. Neither inspect nor an invalid setting may seed SQLite.
use serde_json::Value;
use std::{env, fs, process::Command};

#[test]
fn cli_and_service_share_a_bounded_read_only_snapshot() {
    let old = env::current_dir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(
        root.join("job.json"),
        include_bytes!("../../../../Migration/fixtures/release.json"),
    )
    .unwrap();
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_rdgen-probe"));
        cmd.current_dir(root);
        cmd
    };
    let run = cli()
        .args(["run", "--request", "job.json"])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stdout)
    );
    let path = "docs/ST-001.md";
    fs::create_dir(root.join("docs")).unwrap();
    fs::copy(root.join("out/ST-001-r1/ST-001.md"), root.join(path)).unwrap();
    let keys = "meta.title,missing,body.sections";
    let view = cli()
        .args([
            "inspect", "--input", path, "--select", keys, "--node", "s4.1", "--limit", "1",
        ])
        .output()
        .unwrap();
    let mut expected: Value = serde_json::from_slice(&view.stdout).unwrap();
    expected.as_object_mut().unwrap().remove("v");
    bootstrap::select(root, false).unwrap();
    rdgen_engine::restrict_workspace();
    let inspect = |input, limit| {
        rdgen_engine::inspect(
            input,
            keys.split(',').map(String::from).collect(),
            Some("s4.1".into()),
            limit,
            0,
        )
    };
    let response = inspect(path, 1).unwrap();
    assert_eq!(response["node"]["title"], "Сверка");
    assert_eq!(response["next_cursor"], 1);
    assert_eq!(response, expected);
    assert!(inspect(path, 0).is_err());
    assert!(inspect(path, 201).is_err());
    assert!(inspect("docs/../job.md", 1).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("ST-001.md", "docs/alias.md").unwrap();
        assert!(inspect("docs/alias.md", 1).is_err());
        fs::hard_link(path, "docs/link.md").unwrap();
        assert!(inspect("docs/link.md", 1).is_err());
        fs::remove_file("docs/link.md").unwrap();
    }
    fs::write(
        "appsettings.json",
        serde_json::json!({"FactoryPaths":{"Root":root}}).to_string(),
    )
    .unwrap();
    assert!(inspect(path, 1).is_err());
    fs::write("appsettings.json", "{}").unwrap();
    assert_eq!(inspect(path, 1).unwrap(), expected);
    assert!(!root.join("template.db").exists());
    assert!(!root.join(".rdgen-state/recovery.db").exists());
    env::set_current_dir(old).unwrap();
}
