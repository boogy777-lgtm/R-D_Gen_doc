use crate::{Error, Result};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

static WORKSPACE_ONLY: AtomicBool = AtomicBool::new(false);

/// Irreversible for this process. Call once after bootstrap::select and
/// before serving requests. Desktop file pickers still run in other processes.
pub fn restrict_workspace() {
    WORKSPACE_ONLY.store(true, Ordering::Release);
}

pub fn workspace_only() -> bool {
    WORKSPACE_ONLY.load(Ordering::Acquire)
}

pub fn safe_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_uppercase();
    !stem.is_empty()
        && name.len() <= 180
        && !name.ends_with(['.', ' '])
        && !name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
        && !name.chars().any(char::is_control)
        && !matches!(
            stem.as_str(),
            "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|suffix| {
                suffix.chars().count() == 1 && "0123456789¹²³".contains(suffix)
            })
        })
}

fn link(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    if workspace_only() && meta.is_file() {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return true;
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes junctions and other reparse points.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

/// All public paths are relative to the process's isolated working directory.
pub fn checked(path: &str) -> Result<PathBuf> {
    let mut target = PathBuf::new();
    if path.len() > 1024 {
        return Err(Error::Path);
    }
    for part in path.split('/') {
        if !safe_name(part) && part != ".rdgen" && part != ".rdgen-state" {
            return Err(Error::Path);
        }
        target.push(part);
        match fs::symlink_metadata(&target) {
            Ok(meta) if link(&meta) || !(meta.is_dir() || meta.is_file()) => {
                return Err(Error::Path);
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(target)
}

pub fn read_limited(input: impl Read, max: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(Error::Limit);
    }
    Ok(bytes)
}

pub fn read(path: &str, max: u64) -> Result<Vec<u8>> {
    read_limited(fs::File::open(checked(path)?)?, max)
}

pub fn is_markdown(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
}

pub fn source(path: &str) -> Result<Vec<u8>> {
    if !is_markdown(path) || !(path.starts_with("docs/") || path.starts_with("out/")) {
        return Err(Error::Path);
    }
    read(path, 8 * 1024 * 1024)
}

pub fn output(dir: &str) -> Result<PathBuf> {
    if !dir.starts_with("out/") {
        return Err(Error::Path);
    }
    let path = checked(dir)?;
    if path.try_exists()? {
        return Err(Error::Conflict);
    }
    Ok(path)
}

pub(crate) fn sync_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

pub(crate) fn publish_dir(from: &Path, to: &Path) -> Result<()> {
    #[cfg(target_os = "linux")]
    rustix::fs::renameat_with(
        rustix::fs::CWD,
        from,
        rustix::fs::CWD,
        to,
        rustix::fs::RenameFlags::NOREPLACE,
    )
    .map_err(io::Error::from)?;
    #[cfg(not(target_os = "linux"))]
    {
        if to.try_exists()? {
            return Err(Error::Conflict);
        }
        fs::rename(from, to)?;
    }
    sync_dir(to.parent().ok_or(Error::Path)?)
}

/// Check an explicit read-only configuration path or a path from an OS file
/// picker. This does not relax the relative workspace rules for CLI input.
pub fn external_checked(path: &Path) -> Result<()> {
    use std::path::Component;
    if path.as_os_str().is_empty() || (workspace_only() && path.has_root()) {
        return Err(Error::Path);
    }
    let mut current = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => continue,
            Component::ParentDir => return Err(Error::Path),
            Component::Prefix(prefix) => {
                if !path.is_absolute()
                    || !matches!(
                        prefix.kind(),
                        std::path::Prefix::Disk(_) | std::path::Prefix::UNC(_, _)
                    )
                {
                    return Err(Error::Path);
                }
                current.push(prefix.as_os_str());
                continue;
            }
            Component::RootDir => current.push(component),
            Component::Normal(name) => {
                #[cfg(windows)]
                if name.to_string_lossy().contains(':') {
                    return Err(Error::Path);
                }
                current.push(name);
            }
        }
        let meta = fs::symlink_metadata(&current)?;
        if link(&meta) || !(meta.is_dir() || meta.is_file()) {
            return Err(Error::Path);
        }
    }
    Ok(())
}

pub fn external_read(path: &Path, max: u64) -> Result<Vec<u8>> {
    external_checked(path)?;
    read_limited(fs::File::open(path)?, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_read_is_bounded_and_refuses_indirection() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("АБ.md");
        fs::write(&file, b"abc").unwrap();
        assert_eq!(external_read(&file, 3).unwrap(), b"abc");
        assert!(matches!(external_read(&file, 2), Err(Error::Limit)));
        assert!(external_checked(&dir.path().join("..")).is_err());
        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(dir.path(), &link).unwrap();
            assert!(matches!(
                external_read(&link.join("АБ.md"), 3),
                Err(Error::Path)
            ));
        }
    }
}
