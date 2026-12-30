use super::*;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;

async fn pair(root: &Path, listener: &mut Listener) -> (ClientStream, ServerStream) {
    timeout(Duration::from_secs(3), async {
        tokio::try_join!(connect(root), listener.accept()).unwrap()
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn same_workspace_round_trip_and_listener_replacement() {
    fn stream_bounds<T: AsyncRead + AsyncWrite + Unpin + Send + 'static>() {}
    stream_bounds::<ClientStream>();
    stream_bounds::<ServerStream>();
    let dir = tempfile::Builder::new()
        .prefix("Папка с пробелами ")
        .tempdir()
        .unwrap();
    let root = dir.path();
    let alias = root.join(".");
    let mut listener = Listener::bind(root).unwrap();
    assert!(Listener::bind(&alias).is_err());
    let other = tempfile::tempdir().unwrap();
    assert!(connect(other.path()).await.is_err());
    let (mut client, mut editor) = pair(&alias, &mut listener).await;
    let (mut second, mut second_editor) = pair(root, &mut listener).await;
    client.write_u32(12).await.unwrap();
    second.write_u32(37).await.unwrap();
    assert_eq!(second_editor.read_u32().await.unwrap(), 37);
    assert_eq!(editor.read_u32().await.unwrap(), 12);
    editor.write_u32(99).await.unwrap();
    assert_eq!(client.read_u32().await.unwrap(), 99);
    drop(listener);
    assert!(connect(root).await.is_err());
    let mut next = Listener::bind(root).unwrap();
    pair(root, &mut next).await;
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
}

#[tokio::test]
async fn missing_editor_and_invalid_workspace_fail_promptly() {
    let dir = tempfile::tempdir().unwrap();
    let file = tempfile::NamedTempFile::new().unwrap();
    for path in [dir.path(), file.path(), &dir.path().join("missing")] {
        let result = timeout(Duration::from_secs(1), connect(path))
            .await
            .unwrap();
        assert!(result.is_err());
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}
