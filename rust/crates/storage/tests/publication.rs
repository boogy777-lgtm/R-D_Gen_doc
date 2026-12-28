//! Exercise the real staging, receipt and retry paths in private child
//! directories. Errors injected by recheck are a simulation, not an SMB run.
use std::{
    collections::BTreeMap,
    fs, io,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use storage::{Artifact, Error, Manifest, Publication, Status, Writer, backup_path, status};

const SOURCE: &str = "docs/ST-1.md";
const MEDIA: &str = "docs/photo.png";
const OLD: &[u8] = b"old markdown";
const NEW: &[u8] = b"new markdown";
const ID: &str = "request-015";
const EXPORT: &str = "out/kit";
const CASE: &str = "RDGEN_PUBLICATION_TEST_MODE";

fn publish(update: bool, recheck: impl FnOnce() -> storage::Result<()>) -> storage::Result<()> {
    let source = Artifact::new(SOURCE.into(), OLD);
    let mut files = BTreeMap::new();
    let mut images = BTreeMap::new();
    let mut copies = vec![];
    let docx = b"export bytes".as_slice();
    let path = if update {
        SOURCE
    } else {
        files.insert(
            "docx".into(),
            Artifact::new("out/kit/ST-1.docx".into(), docx),
        );
        images.insert("photo.png".into(), Artifact::new(MEDIA.into(), b"image"));
        copies.push(Artifact::new("out/kit/photo.png".into(), b"image"));
        "out/kit/ST-1.md"
    };
    files.insert("md".into(), Artifact::new(path.into(), NEW));
    let manifest = Manifest {
        request_id: ID.into(),
        fingerprint: "key".into(),
        doc_id: "ST-1".into(),
        revision: "1".into(),
        etag: "version".into(),
        template_sha256: "template".into(),
        template: "synthetic".into(),
        missing: vec![],
        files,
        images: copies,
        backup: update.then(|| Artifact::new(backup_path(ID), OLD)),
    };
    Writer::acquire()?.publish(
        Publication {
            manifest: &manifest,
            md: NEW,
            docx: (!update).then_some(docx),
            images: &images,
            input: Some(&source),
        },
        recheck,
    )
}

fn fixture(dir: &Path) {
    fs::create_dir(dir.join("docs")).unwrap();
    fs::write(dir.join(SOURCE), OLD).unwrap();
    fs::write(dir.join(MEDIA), b"image").unwrap();
}

fn child(dir: &Path, name: &str, mode: &str) -> Command {
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .current_dir(dir)
        .args(["--exact", name])
        .env(CASE, mode);
    child
}

fn verify_retry(update: bool) {
    publish(update, || Ok(())).unwrap();
    assert!(matches!(status(ID, "key").unwrap(), Status::Completed(_)));
    assert!(matches!(publish(update, || Ok(())), Err(Error::Conflict)));
    if update {
        assert_eq!(fs::read(SOURCE).unwrap(), NEW);
        assert_eq!(fs::read(backup_path(ID)).unwrap(), OLD);
    } else {
        assert_eq!(fs::read(SOURCE).unwrap(), OLD);
        assert_eq!(fs::read("out/kit/ST-1.md").unwrap(), NEW);
        assert_eq!(fs::read("out/kit/ST-1.docx").unwrap(), b"export bytes");
        assert_eq!(fs::read("out/kit/photo.png").unwrap(), b"image");
    }
}

#[test]
fn retry_after_disconnect_full_volume_denial_and_external_edits() {
    if let Ok(mode) = std::env::var(CASE) {
        let update = mode == "update";
        for kind in [
            io::ErrorKind::ConnectionReset,
            io::ErrorKind::StorageFull,
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::Interrupted,
        ] {
            let error = publish(update, || {
                // Both files or the new Markdown are on disk but not visible.
                thread::sleep(Duration::from_millis(40));
                assert_eq!(fs::read(SOURCE).unwrap(), OLD);
                assert!(!Path::new(EXPORT).exists());
                Err(io::Error::from(kind).into())
            });
            assert!(matches!(error, Err(Error::Io(e)) if e.kind() == kind));
            assert_eq!(status(ID, "key").unwrap(), Status::Failed);
            assert!(!Path::new(EXPORT).exists());
            assert_eq!(fs::read(SOURCE).unwrap(), OLD);
        }
        let lost = publish(update, || {
            fs::remove_file(SOURCE)?;
            Ok(())
        });
        assert!(lost.is_err());
        assert!(!Path::new(SOURCE).exists());
        fs::write(SOURCE, OLD).unwrap();
        let changed = publish(update, || {
            fs::rename(SOURCE, "docs/renamed.md")?;
            fs::write(SOURCE, b"external")?;
            Ok(())
        });
        assert!(matches!(changed, Err(Error::Conflict)));
        assert_eq!(fs::read("docs/renamed.md").unwrap(), OLD);
        assert_eq!(fs::read(SOURCE).unwrap(), b"external");
        fs::write(SOURCE, OLD).unwrap();
        if !update {
            let changed = publish(false, || {
                fs::write(MEDIA, b"externally changed image")?;
                Ok(())
            });
            assert!(matches!(changed, Err(Error::Conflict)));
            assert!(!Path::new(EXPORT).exists());
            fs::write(MEDIA, b"image").unwrap();
        }
        verify_retry(update);
        // Corruption of the journal must not turn into a false success.
        let path = format!(".rdgen-state/{}.json", storage::digest(ID.as_bytes()));
        let mut rec: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        rec["state"] = "unknown".into();
        fs::write(&path, rec.to_string()).unwrap();
        assert!(matches!(status(ID, "key"), Err(Error::Damaged)));
        if update {
            rec["state"] = "pending".into();
            fs::write(&path, rec.to_string()).unwrap();
            fs::remove_file(backup_path(ID)).unwrap();
            assert!(matches!(status(ID, "key"), Err(Error::Damaged)));
        }
        return;
    }
    for mode in ["update", "release"] {
        let dir = tempfile::tempdir().unwrap();
        fixture(dir.path());
        assert!(
            child(
                dir.path(),
                "retry_after_disconnect_full_volume_denial_and_external_edits",
                mode
            )
            .status()
            .unwrap()
            .success()
        );
    }
}

#[test]
fn kill_after_staging_prevents_partial_release_and_allows_restart() {
    if let Ok(mode) = std::env::var(CASE) {
        let update = mode.starts_with("update");
        if mode.ends_with("-restart") {
            assert_eq!(status(ID, "key").unwrap(), Status::Pending);
            verify_retry(update);
            return;
        }
        publish(update, || {
            fs::write("ready", b"")?;
            loop {
                thread::park();
            }
        })
        .unwrap();
        unreachable!();
    }
    const NAME: &str = "kill_after_staging_prevents_partial_release_and_allows_restart";
    for mode in ["update", "release"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fixture(root);
        let mut process = child(root, NAME, mode).spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while !root.join("ready").exists() {
            if Instant::now() > deadline || process.try_wait().unwrap().is_some() {
                let _ = process.kill();
                let _ = process.wait();
                panic!("publisher never staged {mode}");
            }
            thread::sleep(Duration::from_millis(10));
        }
        process.kill().unwrap();
        process.wait().unwrap();
        assert!(!root.join(EXPORT).exists());
        assert_eq!(fs::read(root.join(SOURCE)).unwrap(), OLD);
        assert!(
            child(root, NAME, &format!("{mode}-restart"))
                .status()
                .unwrap()
                .success()
        );
    }
}

#[test]
fn held_writer_has_a_deadline() {
    if std::env::var_os(CASE).is_some() {
        assert!(matches!(Writer::acquire(), Err(Error::Busy)));
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let private = dir.path().join(".rdgen-state");
    fs::create_dir(&private).unwrap();
    let lock = fs::File::create(private.join("writer.lock")).unwrap();
    lock.lock().unwrap();
    let mut waiter = child(dir.path(), "held_writer_has_a_deadline", "wait")
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while waiter.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = waiter.kill();
            let _ = waiter.wait();
            panic!("blocked writer did not time out");
        }
        thread::sleep(Duration::from_millis(25));
    }
    assert!(waiter.wait().unwrap().success());
}
