use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use tokio::time::{sleep, timeout};
use uuid::Uuid;
use windows_sys::Win32::Foundation::{ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_SHARING_VIOLATION};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_READ,
};

pub type ClientStream = NamedPipeClient;
pub type ServerStream = NamedPipeServer;

// Inherit the user's local profile ACL. Never place capabilities in a shared
// temp directory, a workspace, a junction or a remote profile redirect.
fn registration(root: &Path, create: bool) -> io::Result<PathBuf> {
    let profile = std::env::home_dir()
        .ok_or(io::ErrorKind::NotFound)?
        .canonicalize()?;
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?)
        .canonicalize()?;
    let Some(Component::Prefix(drive)) = base.components().next() else {
        return Err(io::ErrorKind::PermissionDenied.into());
    };
    if !matches!(drive.kind(), Prefix::VerbatimDisk(_) | Prefix::Disk(_))
        || !base.starts_with(&profile)
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let directory = base.join("RDGen-ipc");
    let path = super::endpoint(root, &directory)?;
    if create
        && let Err(e) = fs::create_dir(&directory)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    let meta = fs::symlink_metadata(&directory)?;
    if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    match fs::symlink_metadata(&path) {
        Ok(meta)
            if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 =>
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    Ok(path)
}

fn name(id: Uuid) -> String {
    format!(r"\\.\pipe\rdgen-{}", id.simple())
}

fn pipe(name: &str, first: bool) -> io::Result<ServerStream> {
    ServerOptions::new()
        .first_pipe_instance(first)
        .reject_remote_clients(true)
        .create(name)
}

pub struct Listener {
    name: String,
    pending: ServerStream,
    client_key: u128,
    server_key: u128,
    _registration: File,
}

impl Listener {
    pub fn bind(root: &Path) -> io::Result<Self> {
        let path = registration(root, true)?;
        // The writer denies competing writers and deletes. Closing its handle
        // (including process termination) withdraws this editor's registration.
        let mut file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|e| {
                if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) {
                    io::ErrorKind::AddrInUse.into()
                } else {
                    e
                }
            })?;
        if !file.metadata()?.is_file() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        file.set_len(0)?;
        // Pipe names can be enumerated. Two independent, per-launch keys
        // authenticate each side before any application bytes are exchanged.
        let id = Uuid::new_v4();
        let name = name(id);
        let pending = pipe(&name, true)?;
        let client_key = Uuid::new_v4().as_u128();
        let server_key = Uuid::new_v4().as_u128();
        file.write_all(id.as_bytes())?;
        file.write_all(&client_key.to_be_bytes())?;
        file.write_all(&server_key.to_be_bytes())?;
        Ok(Self {
            name,
            pending,
            client_key,
            server_key,
            _registration: file,
        })
    }

    pub async fn accept(&mut self) -> io::Result<ServerStream> {
        loop {
            let result = self.pending.connect().await;
            // Replace the listener before the first await on an untrusted
            // peer. Even cancelling a handshake leaves a live pipe instance.
            let mut stream = std::mem::replace(&mut self.pending, pipe(&self.name, false)?);
            if let Err(e) = result {
                if e.raw_os_error() == Some(ERROR_NO_DATA as i32) {
                    continue;
                }
                return Err(e);
            }
            let handshake = async {
                if stream.read_u128().await? != self.client_key {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                stream.write_u128(self.server_key).await
            };
            if let Ok(Ok(())) = timeout(Duration::from_millis(750), handshake).await {
                return Ok(stream);
            }
        }
    }
}

pub(super) async fn connect(root: &Path) -> io::Result<ClientStream> {
    let mut registration = File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(registration(root, false)?)?;
    let mut read_key = || -> io::Result<_> {
        let mut bytes = [0; 16];
        registration.read_exact(&mut bytes)?;
        Ok(Uuid::from_bytes(bytes))
    };
    let name = name(read_key()?);
    let client_key = read_key()?;
    let server_key = read_key()?;
    drop(registration);
    let mut stream = loop {
        match ClientOptions::new().open(&name) {
            Ok(stream) => break stream,
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                sleep(Duration::from_millis(10)).await;
            }
            Err(e) => return Err(e),
        }
    };
    stream.write_all(client_key.as_bytes()).await?;
    if stream.read_u128().await? != server_key.as_u128() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(stream)
}

#[tokio::test]
async fn bad_proof_cannot_take_down_the_listener() {
    let root = tempfile::tempdir().unwrap();
    let path = registration(root.path(), true).unwrap();
    fs::write(&path, b"stale").unwrap();
    let mut listener = Listener::bind(root.path()).unwrap();
    let mut untrusted = ClientOptions::new().open(&listener.name).unwrap();
    untrusted.write_u128(0).await.unwrap();
    let _pair = timeout(Duration::from_secs(3), async {
        tokio::try_join!(listener.accept(), super::connect(root.path())).unwrap()
    })
    .await
    .unwrap();
    assert!(
        timeout(Duration::from_secs(2), untrusted.read_u128())
            .await
            .unwrap()
            .is_err()
    );
    drop(listener);
    assert!(!path.exists());
}

#[tokio::test]
async fn wrong_server_key_fails_before_client_payload() {
    let root = tempfile::tempdir().unwrap();
    let mut listener = Listener::bind(root.path()).unwrap();
    let fake_server = async {
        listener.pending.connect().await.unwrap();
        assert_eq!(
            listener.pending.read_u128().await.unwrap(),
            listener.client_key
        );
        listener.pending.write_u128(0).await.unwrap();
    };
    let ((), result) = timeout(Duration::from_secs(3), async {
        tokio::join!(fake_server, super::connect(root.path()))
    })
    .await
    .unwrap();
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
}
