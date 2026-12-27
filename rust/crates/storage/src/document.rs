//! First save has no previous file to back up. Later edits use Writer::publish.
use crate::{Artifact, Error, Result, Writer, atomic, checked, digest, safe_name, source};
use std::fs;

impl Writer {
    pub fn create_document(&self, id: &str, data: &[u8]) -> Result<Artifact> {
        if !safe_name(id) {
            return Err(Error::Path);
        }
        if data.len() > 8 * 1024 * 1024 {
            return Err(Error::Limit);
        }
        let name = format!("docs/{id}.md");
        let target = checked(&name)?;
        if target.try_exists()? {
            return Err(Error::Conflict);
        }
        fs::create_dir_all(checked("docs")?)?;
        atomic(&target, data, false)?;
        let file = Artifact::new(name, data);
        if digest(&source(&file.path)?) != file.sha256 {
            return Err(Error::Damaged);
        }
        Ok(file)
    }
}
