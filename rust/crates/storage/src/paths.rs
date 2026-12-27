use crate::{Error, Result};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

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
