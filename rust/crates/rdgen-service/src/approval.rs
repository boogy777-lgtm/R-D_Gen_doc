//! A client may impersonate an app. Only the installed native process can
//! answer this private, one-use pipe. Neither its token nor a 'yes' flag is
//! accepted in any MCP request. Dropping the server cancels a pending dialog.
use crate::editor::{Reply, failure};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub struct Request {
    pub id: String,
    pub mode: String,
    pub source: Value,
    pub changes: Value,
    pub doc_id: String,
}
impl Request {
    pub fn preview(&self, offset: usize) -> Reply {
        rdgen_engine::submit(
            &self.source,
            &self.changes,
            &self.mode,
            &self.id,
            true,
            offset,
        )
        .map_err(failure)
    }
    fn pending(&self, phase: &str) -> Value {
        json!({"state":"pending","phase":phase,"doc_id":self.doc_id,"request_id":self.id})
    }
}
type Current = Arc<Mutex<Value>>;
#[derive(Default)]
pub struct Jobs {
    status: Option<Current>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Jobs {
    fn drop(&mut self) {
        // Revoke the session before waiting for a pending confirmation to close.
        self.status = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn database() -> Result<(), Value> {
    bootstrap::verify_existing().map_err(|e| json!({"code":"WORKSPACE_ERROR","message":e.to_string(),"action":"Проверьте обе базы на копии. Откройте рабочую папку в редакторе."}))
}
fn busy() -> Value {
    json!({"code":"BUSY","message":"Завершите подтверждение в Rune"})
}
impl Jobs {
    pub fn status(&self, doc: &str, id: Option<&str>) -> Reply {
        if let Some(slot) = &self.status {
            let value = slot.lock().map_err(|_| busy())?;
            if value["doc_id"] == doc
                && id.is_none_or(|k| value["request_id"] == k)
                && value["state"] != "completed"
            {
                return Ok(value.clone());
            }
        }
        rdgen_engine::status(doc, id).map_err(failure)
    }
    pub fn start(&mut self, job: Request, files: Value) -> Reply {
        if let Some(slot) = &self.status {
            let active = slot.lock().map_err(|_| busy())?;
            if active["state"] == "pending" {
                return if active["request_id"] == job.id {
                    Ok(active.clone())
                } else {
                    Err(busy())
                };
            }
        }
        if files["md"]["sha256"].as_str().is_none() {
            return Err(crate::editor::invalid());
        }
        let current = job.preview(0)?;
        if current["files"] != files {
            return Err(failure(storage::Error::Conflict.into()));
        }
        if current["state"] == "completed" {
            return Ok(current);
        }
        database()?;
        let diff = rdgen_engine::diff(&job.source, &job.changes).map_err(failure)?;
        let token = Uuid::new_v4().simple().to_string();
        let data = json!({"document":job.doc_id,"mode":job.mode,"files":files,
             "version":job.source["if_match"],"diff":diff,"token":token,
             "workspace":std::env::current_dir().map_err(|_|busy())?.display().to_string()});
        let state = job.pending("confirm");
        let slot = Arc::new(Mutex::new(state.clone()));
        let weak = Arc::downgrade(&slot);
        let worker = std::thread::Builder::new()
            .name("native-approval".into())
            .spawn(move || {
                storage::restrict_workspace();
                let result = run(&job, &files, &weak, || prompt(data, &token, &weak));
                if let Some(slot) = weak.upgrade()
                    && let Ok(mut status) = slot.lock()
                {
                    *status = result.unwrap_or_else(|mut error| {
                        error["state"] = json!("failed");
                        error["request_id"] = json!(job.id);
                        error["doc_id"] = json!(job.doc_id);
                        error
                    });
                }
            })
            .map_err(|_| busy())?;
        self.status = Some(slot);
        self.worker = Some(worker);
        Ok(state)
    }
}

fn run(
    job: &Request,
    files: &Value,
    weak: &Weak<Mutex<Value>>,
    confirm: impl FnOnce() -> std::io::Result<bool>,
) -> Reply {
    let hint = "Проверьте доступ к экрану и разрешение на запуск окна подтверждения.";
    let accepted = confirm().map_err(|_| json!({"code":"NO_APPROVER","message":hint}))?;
    if !accepted {
        return Ok(
            json!({"state":"rejected","request_id":job.id,"doc_id":job.doc_id,"message":"Запись отменена"}),
        );
    }
    let slot = weak.upgrade().ok_or_else(busy)?;
    *slot.lock().map_err(|_| busy())? = job.pending("publish");
    database()?;
    rdgen_engine::submit_confirmed(&job.source, &job.changes, &job.mode, &job.id, files)
        .map_err(failure)
}

fn approver_exe() -> std::io::Result<std::path::PathBuf> {
    // The editor always reopens its own image. There is no
    // fallback to another binary, PATH, or a setting from the workspace.
    let exe = std::env::current_exe()?;
    let metadata = std::fs::symlink_metadata(&exe)?;
    if !metadata.is_file() {
        return Err(std::io::Error::other("Missing native application"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(std::io::Error::other("Unexpected reparse point"));
        }
    }
    Ok(exe)
}

fn prompt(data: Value, token: &str, session: &Weak<Mutex<Value>>) -> std::io::Result<bool> {
    let exe = approver_exe()?;
    let mut command = Command::new(&exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // The child needs
        // only its Rune window and explicitly inherited approval pipes.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .arg("--confirm-mcp")
        .current_dir(exe.parent().unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    if let Err(e) = child
        .stdin
        .take()
        .unwrap()
        .write_all(data.to_string().as_bytes())
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(std::io::Error::other("Rune stopped"));
            }
            let mut answer = String::new();
            child
                .stdout
                .take()
                .unwrap()
                .take(128)
                .read_to_string(&mut answer)?;
            return Ok(answer == token);
        }
        if start.elapsed() > Duration::from_secs(180) || session.strong_count() == 0 {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs};
    #[test]
    fn portable_approver_is_the_running_image() {
        assert_eq!(approver_exe().unwrap(), env::current_exe().unwrap());
    }

    #[test]
    fn denied_approval_lost_response_restart_and_release_replay() {
        let old = env::current_dir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        bootstrap::select(dir.path(), false).unwrap();
        rdgen_engine::restrict_workspace();
        bootstrap::initialize().unwrap();
        let file = "docs/ST-001.md";
        let initial = include_str!("../../../../Migration/mcp/ST-001.md");
        fs::write(file, initial).unwrap();
        let source = || {
            let tag = rdgen_engine::inspect(file, vec![], None, 1, 0).unwrap();
            json!({"file":file,"if_match":tag["etag"]})
        };
        let request = |mode: &str, changes: Value| Request {
            source: source(),
            changes,
            mode: mode.into(),
            id: format!("mcp-approval-{mode}"),
            doc_id: "ST-001".into(),
        };
        let save = request("save", json!([{"id":"s4.1","value":"После согласования."}]));
        let files = save.preview(0).unwrap()["files"].clone();
        let state = Arc::new(Mutex::new(Value::Null));
        let weak = Arc::downgrade(&state);
        assert_eq!(
            run(&save, &files, &weak, || Ok(false)).unwrap()["state"],
            "rejected"
        );
        assert_eq!(fs::read_to_string(file).unwrap(), initial);
        assert_eq!(
            rdgen_engine::status("ST-001", None).unwrap()["state"],
            "unknown"
        );
        let stale = run(&save, &files, &weak, || {
            fs::write(file, initial.replace("Сверка", "Исправлено в Obsidian"))?;
            Ok(true)
        })
        .unwrap_err();
        assert_eq!(stale["code"], "CONFLICT");
        assert!(
            fs::read_to_string(file)
                .unwrap()
                .contains("Исправлено в Obsidian")
        );
        fs::write(file, initial).unwrap();
        let _lost = run(&save, &files, &weak, || Ok(true)).unwrap();
        let recovered = Jobs::default().status("ST-001", Some(&save.id)).unwrap();
        assert_eq!(recovered["files"], files);
        assert_eq!(save.preview(0).unwrap(), recovered);
        let release = request("release", json!([]));
        let dry = release.preview(0).unwrap();
        let receipt = run(&release, &dry["files"], &weak, || Ok(true)).unwrap();
        assert_eq!(receipt["files"], dry["files"]);
        assert_eq!(Jobs::default().status("ST-001", None).unwrap(), receipt);
        assert_eq!(release.preview(0).unwrap(), receipt);
        assert_eq!(fs::read_dir("out").unwrap().count(), 1);
        assert!(std::path::Path::new(receipt["manifest"].as_str().unwrap()).is_file());
        env::set_current_dir(old).unwrap();
    }
}
