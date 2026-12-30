//! An explicit local command, outside of the MCP transport. The directory
//! must be new so a demo cannot overwrite a user's project or configuration.
use serde_json::json;
use std::{env, fs, io::Write, path::Path};

const EXAMPLE: &[u8] = include_bytes!("../../../../Migration/mcp/ST-001.md");

fn create(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut dst = fs::File::create_new(path)?;
    dst.write_all(bytes)?;
    dst.sync_all()
}

pub fn prepare(folder: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let project = env::current_dir()?.join(folder);
    if project
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("Недопустимый путь проекта".into());
    }
    let parent = project.parent().ok_or("Недопустимый путь проекта")?;
    for ancestor in parent.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        let meta = fs::symlink_metadata(ancestor)?;
        if !meta.is_dir() || meta.is_symlink() {
            return Err("Нужен локальный каталог без ссылок".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err("Каталог содержит ссылку".into());
            }
        }
    }
    if !matches!(
        project.components().next_back(),
        Some(std::path::Component::Normal(_))
    ) {
        return Err("Недопустимый путь проекта".into());
    }
    fs::create_dir(&project)?;
    let workspace = project.join("Workspace");
    fs::create_dir(&workspace)?;
    fs::create_dir(workspace.join("docs"))?;
    create(&workspace.join("docs/ST-001.md"), EXAMPLE)?;
    let exe = env::current_exe()?;
    let oc = json!({
        "experimental":{"mcp_apps":true},
        "mcp":{"servers":{"demo":{
            "type":"local","command":[exe,"--workspace",workspace],
            "protocol":"legacy","codemode":false
        }}}
    });
    let dsh = json!({"serverName":"demo","transport":"stdio","command":exe,"args":["--workspace",workspace]});
    create(
        &project.join("dsh-client.json"),
        &serde_json::to_vec_pretty(&dsh)?,
    )?;
    create(
        &project.join("opencode.json"),
        &serde_json::to_vec_pretty(&oc)?,
    )?;
    println!(
        "{}",
        json!({"ok":true,"project":project,"workspace":workspace,"document":"ST-001"})
    );
    Ok(())
}
