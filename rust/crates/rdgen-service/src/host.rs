//! The editor owns the listener, the worker pool and all live sessions.
//! No request can switch the process working directory or start a second server.
use crate::{AsyncRwTransport, Server, ServiceExt};
use rdgen_ipc::{Listener, ServerStream, wire};
use std::io;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Semaphore;
use tokio::sync::oneshot;
use tokio::time::timeout;

pub struct Host {
    worker: Option<(oneshot::Sender<()>, std::thread::JoinHandle<()>)>,
}

impl Host {
    pub fn start() -> io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(6)
            .build()?;
        let root = std::env::current_dir()?;
        let listener = {
            let _context = runtime.enter();
            match Listener::bind(&root) {
                Ok(listener) => Some(listener),
                Err(e) if e.kind() == io::ErrorKind::AddrInUse => None,
                Err(e) => return Err(e),
            }
        };
        let (stop, mut closed) = oneshot::channel();
        let worker = std::thread::Builder::new()
            .name("rdgen-connections".into())
            .spawn(move || {
                runtime.block_on(async move {
                    // A second editor on the same directory takes over only
                    // after the owner has closed its listener.
                    let mut leader = listener;
                    while leader.is_none() {
                        tokio::select! {
                            _ = &mut closed => return,
                            _ = tokio::time::sleep(Duration::from_secs(1)) => {
                                leader = Listener::bind(&root).ok();
                            }
                        }
                    }
                    if let Some(listener) = leader {
                        accept(listener, closed).await;
                    }
                });
                runtime.shutdown_timeout(Duration::from_secs(2));
            })?;
        Ok(Self {
            worker: Some((stop, worker)),
        })
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Some((stop, worker)) = self.worker.take() {
            let _ = stop.send(());
            let _ = worker.join();
        }
    }
}

async fn accept(mut listener: Listener, mut closed: oneshot::Receiver<()>) {
    let slots = Arc::new(Semaphore::new(32));
    loop {
        tokio::select! {
            _ = &mut closed => break,
            connection = listener.accept() => match connection {
                Ok(stream) => {
                    if let Ok(permit) = slots.clone().try_acquire_owned() {
                        tokio::spawn(async move {
                            let _permit = permit;
                            let _ = serve(stream).await;
                        });
                    }
                },
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            },
        }
    }
}

async fn serve(mut stream: ServerStream) -> io::Result<()> {
    stream.write_all(wire::VERSION).await?;
    let mode = timeout(Duration::from_secs(5), stream.read_u8()).await??;
    match mode {
        wire::MCP => {
            let (rx, tx) = tokio::io::split(stream);
            let transport =
                AsyncRwTransport::new_server(rx, tx).with_max_line_length(wire::MAX_INPUT);
            if let Ok(session) =
                timeout(Duration::from_secs(30), Server::default().serve(transport)).await?
            {
                let _ = session.waiting().await;
            }
        }
        wire::CLI => {
            let (args, input) = timeout(Duration::from_secs(60), async {
                let args = wire::receive(&mut stream, wire::MAX_ARGS).await?;
                let args: Vec<String> = serde_json::from_slice(&args)?;
                let input = wire::receive(&mut stream, wire::MAX_INPUT).await?;
                Ok::<_, io::Error>((args, input))
            })
            .await??;
            let (exit, text) = tokio::task::spawn_blocking(move || {
                storage::restrict_workspace();
                let argv = std::iter::once("rdgen".into()).chain(args.into_iter().map(Into::into));
                rdgen_engine::dispatch(argv, &mut input.as_slice())
            })
            .await?;
            stream.write_u8(exit).await?;
            wire::send(&mut stream, text.as_bytes()).await?;
            // Closing the server end of a named pipe can discard unread data.
            let _ = timeout(Duration::from_secs(2), stream.read_u8()).await;
        }
        _ => return Err(io::ErrorKind::InvalidData.into()),
    }
    Ok(())
}
