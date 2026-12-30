//! First save has no previous file to back up. Later edits use Writer::publish.
use crate::{Artifact, Error, Result, Writer, atomic, checked, digest, safe_name, source};
use std::fs;

impl Writer {
    pub fn create_document(&self, id: &str, data: &[u8]) -> Result<Artifact> {
        if !safe_name(id) {
            return Err(Error::Path);
        }
        self.create_markdown(&format!("docs/{id}.md"), data)
    }

    /// Keep the original file name and extension on recovery. Never replace
    /// a document recreated by an external editor during the move.
    pub fn create_markdown(&self, path: &str, data: &[u8]) -> Result<Artifact> {
        if !path.strip_prefix("docs/").is_some_and(safe_name) || !crate::is_markdown(path) {
            return Err(Error::Path);
        }
        if data.len() > 8 * 1024 * 1024 {
            return Err(Error::Limit);
        }
        let target = checked(path)?;
        if target.try_exists()? {
            return Err(Error::Conflict);
        }
        fs::create_dir_all(checked("docs")?)?;
        atomic(&target, data, false)?;
        let file = Artifact::new(path.into(), data);
        if digest(&source(&file.path)?) != file.sha256 {
            return Err(Error::Damaged);
        }
        Ok(file)
    }
}

impl Writer {
    /// Write the settings overlay only. Leave workspace appsettings files intact.
    pub fn write_preferences(&self, bytes: &[u8], expected: Option<&str>) -> Result<()> {
        let path = ".rdgen-state/settings.json";
        let target = checked(path)?;
        if bytes.len() > 1024 * 1024 {
            return Err(Error::Limit);
        }
        let current = target
            .try_exists()?
            .then(|| crate::read(path, 1024 * 1024))
            .transpose()?;
        if current.as_deref().map(digest).as_deref() != expected {
            return Err(Error::Conflict);
        }
        atomic(&target, bytes, expected.is_some())
    }
}

/// Only for paths explicitly returned by the desktop Save dialog. Never
/// replace a file, even if it appeared after the dialog closed.
pub fn export_copy(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return Err(Error::Path);
    };
    if !path.is_absolute()
        || !safe_name(name)
        || !(crate::is_markdown(name) || name.to_ascii_lowercase().ends_with(".docx"))
    {
        return Err(Error::Path);
    }
    crate::external_checked(path.parent().ok_or(Error::Path)?)?;
    if bytes.len() > 64 * 1024 * 1024 {
        return Err(Error::Limit);
    }
    atomic(path, bytes, false)
}

impl Writer {
    /// Preflight the entire bundle under the writer lock. Publish Markdown
    /// last so a crash can leave reusable images but no broken document.
    pub fn import_document(
        &self,
        id: &str,
        data: &[u8],
        images: &std::collections::BTreeMap<String, Vec<u8>>,
    ) -> Result<Artifact> {
        if !safe_name(id) || !safe_name(&format!("{id}.docx")) {
            return Err(Error::Path);
        }
        if checked(&format!("docs/{id}.md"))?.try_exists()? {
            return Err(Error::Conflict);
        }
        let mut files = Vec::new();
        for (relative, bytes) in images {
            if !relative
                .split('/')
                .all(|segment| safe_name(segment) && !crate::is_markdown(segment))
                || !relative.rsplit_once('.').is_some_and(|(_, ext)| {
                    matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png")
                })
                || relative.split('/').next().is_some_and(|dir| {
                    matches!(dir.to_lowercase().as_str(), "_справочники" | "_шаблоны")
                })
            {
                return Err(Error::Path);
            }
            let path = format!("docs/{relative}");
            if checked(&path)?.try_exists()? && crate::read(&path, crate::MAX_IMAGE)? != *bytes {
                return Err(Error::Conflict);
            }
            files.push((path, bytes));
        }
        for (path, bytes) in &files {
            let target = checked(path)?;
            if !target.try_exists()? {
                fs::create_dir_all(target.parent().ok_or(Error::Path)?)?;
                atomic(&checked(path)?, bytes, false)?;
            }
        }
        for (path, bytes) in files {
            if crate::read(&path, crate::MAX_IMAGE)? != *bytes {
                return Err(Error::Conflict);
            }
        }
        self.create_document(id, data)
    }
}
