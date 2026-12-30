use rustix::{fs::OFlags, process::geteuid};
use std::fs::{self, File, TryLockError};
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use tokio::net::{UnixListener, UnixStream};

pub type ClientStream = UnixStream;
pub type ServerStream = UnixStream;

fn socket(root: &Path, create: bool) -> io::Result<PathBuf> {
    // Keep sun_path short even for workspaces with long, non-UTF-8 paths.
    let uid = geteuid().as_raw();
    let directory = Path::new("/tmp")
        .canonicalize()?
        .join(format!("rdgen-{uid}"));
    let path = super::endpoint(root, &directory)?;
    if create
        && let Err(e) = fs::DirBuilder::new().mode(0o700).create(&directory)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    let meta = fs::symlink_metadata(&directory)?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(path)
}

fn check_socket(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.file_type().is_socket() || meta.uid() != geteuid().as_raw() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    Ok(())
}

pub struct Listener {
    listener: UnixListener,
    path: PathBuf,
    _lock: File,
}

impl Listener {
    pub fn bind(root: &Path) -> io::Result<Self> {
        let path = socket(root, true)?;
        // Keep a stable lock inode across restarts. Never probe and unlink a
        // socket based solely on a failed connection to a busy editor.
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(OFlags::NOFOLLOW.bits() as i32)
            .open(path.with_extension("lock"))?;
        lock.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => io::ErrorKind::AddrInUse.into(),
            TryLockError::Error(e) => e,
        })?;
        match check_socket(&path) {
            Ok(()) => fs::remove_file(&path)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let listener = UnixListener::bind(&path)?;
        Ok(Self {
            listener,
            path,
            _lock: lock,
        })
    }

    pub async fn accept(&mut self) -> io::Result<ServerStream> {
        loop {
            let (stream, _) = self.listener.accept().await?;
            if same_user(&stream) {
                return Ok(stream);
            }
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // The lock is still held, so another listener cannot own this path yet.
        let _ = fs::remove_file(&self.path);
    }
}

fn same_user(stream: &UnixStream) -> bool {
    stream
        .peer_cred()
        .is_ok_and(|cred| cred.uid() == geteuid().as_raw())
}

pub(super) async fn connect(root: &Path) -> io::Result<ClientStream> {
    let path = socket(root, false)?;
    check_socket(&path)?;
    let stream = UnixStream::connect(path).await?;
    if !same_user(&stream) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(stream)
}

#[tokio::test]
async fn recovers_a_stale_socket() {
    let root = tempfile::tempdir().unwrap();
    let path = socket(root.path(), true).unwrap();
    drop(UnixListener::bind(&path).unwrap());
    assert!(connect(root.path()).await.is_err());
    drop(Listener::bind(root.path()).unwrap());
    assert!(!path.exists());
}

#[tokio::test]
async fn per_user_directory_preserves_unrelated_files() {
    let root = tempfile::tempdir().unwrap();
    let path = socket(root.path(), true).unwrap();
    let dir = fs::symlink_metadata(path.parent().unwrap()).unwrap();
    assert_eq!(dir.mode() & 0o777, 0o700);
    assert_eq!(dir.uid(), geteuid().as_raw());
    fs::write(&path, "other").unwrap();
    assert!(Listener::bind(root.path()).is_err());
    assert!(connect(root.path()).await.is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "other");
    fs::remove_file(path).unwrap();
}
