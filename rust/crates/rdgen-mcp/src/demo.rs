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
    let parent = project.parent().ok_or(storage::Error::Path)?;
    storage::external_checked(parent)?;
    if !matches!(
        project.components().next_back(),
        Some(std::path::Component::Normal(_))
    ) {
        return Err(storage::Error::Path.into());
    }
    fs::create_dir(&project)?;
    let workspace = project.join("Workspace");
    bootstrap::select(&workspace, true)?;
    bootstrap::initialize()?;
    create(&storage::checked("docs/ST-001.md")?, EXAMPLE)?;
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
