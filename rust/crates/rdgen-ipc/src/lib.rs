//! Per-user local editor connections, scoped to a canonical workspace directory.
#![forbid(unsafe_code)]

use sha2::{Digest, Sha256};
use std::fmt::Write;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(unix)]
#[path = "unix.rs"]
mod local;
#[cfg(windows)]
#[path = "windows.rs"]
mod local;

pub use local::{ClientStream, Listener, ServerStream};

// Neither side writes any discovery data into the document directory. In
// particular, opening someone else's workspace cannot supply a pipe address.
fn endpoint(root: &Path, directory: &Path) -> io::Result<PathBuf> {
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    if directory.starts_with(&root) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut name = String::with_capacity(64);
    for byte in Sha256::digest(root.as_os_str().as_encoded_bytes()) {
        write!(name, "{byte:02x}").expect("writing to a String");
    }
    Ok(directory.join(name))
}

/// Missing endpoints fail immediately. A busy listener or stalled peer cannot
/// keep a client waiting indefinitely during connection establishment.
pub async fn connect(root: &Path) -> io::Result<ClientStream> {
    tokio::time::timeout(Duration::from_secs(2), local::connect(root)).await?
}

pub mod wire;

#[cfg(test)]
mod tests;
