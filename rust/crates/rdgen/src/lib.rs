//! Local transports only. The client never opens a document or launches the editor.
#![forbid(unsafe_code)]
use rdgen_ipc::{ClientStream, wire};
use serde_json::json;
use std::{
    ffi::OsString,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const OFFLINE: &str = "APP_NOT_RUNNING";
const DISCONNECTED: &str = "APP_DISCONNECTED";
const HINT: &str = "Откройте эту рабочую папку в rdgen-desktop и повторите подключение.";

fn fail(code: &str, message: &str, exit: u8) -> ExitCode {
    println!(
        "{}",
        json!({"v":1,"ok":false,"state":"failed","errors":[{"code":code,"message":message}]})
    );
    exit.into()
}

async fn connect(root: &Path) -> io::Result<ClientStream> {
    let mut stream = rdgen_ipc::connect(root).await?;
    let mut version = [0; 4];
    tokio::time::timeout(Duration::from_secs(2), stream.read_exact(&mut version)).await??;
    if &version != wire::VERSION {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(stream)
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("local IPC runtime")
}

pub fn cli(args: Vec<OsString>) -> ExitCode {
    if args.len() == 1 && (args[0] == "--version" || args[0] == "-V") {
        println!(
            "rdgen {}",
            option_env!("RDGEN_PILOT_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
        );
        return ExitCode::SUCCESS;
    }
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!(
            "rdgen [--workspace PATH] <init|schema|inspect|templates|run|status|index> [OPTIONS]\n{HINT}"
        );
        return ExitCode::SUCCESS;
    }
    let mut root = None;
    let mut forwarded = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let value = if arg == "--workspace" {
            args.next()
        } else if let Some(path) = arg.to_str().and_then(|s| s.strip_prefix("--workspace=")) {
            Some(path.into())
        } else if let Ok(text) = arg.into_string() {
            forwarded.push(text);
            continue;
        } else {
            return fail("INVALID_REQUEST", "Аргумент не в UTF-8", 2);
        };
        if root.is_some() || value.as_ref().is_none_or(|v| v.is_empty()) {
            return fail("INVALID_REQUEST", "Укажите одну рабочую папку", 2);
        }
        root = value.map(PathBuf::from);
    }
    let args = serde_json::to_vec(&forwarded).expect("string arguments");
    if args.len() > wire::MAX_ARGS {
        return fail("LIMIT", "Слишком длинная команда", 2);
    }
    let root = root.unwrap_or_else(|| PathBuf::from("."));
    runtime().block_on(async {
        let Ok(mut stream) = connect(&root).await else {
            return fail(OFFLINE, HINT, 6);
        };
        if stream.write_u8(wire::CLI).await.is_err() {
            return fail(DISCONNECTED, HINT, 6);
        }
        let mut input = Vec::new();
        if forwarded.windows(2).any(|p| p == ["--request", "-"])
            || forwarded.iter().any(|s| s == "--request=-")
        {
            if io::stdin()
                .lock()
                .take(wire::MAX_INPUT as u64 + 1)
                .read_to_end(&mut input)
                .is_err()
            {
                return fail("INVALID_REQUEST", "Ошибка чтения stdin", 2);
            }
            if input.len() > wire::MAX_INPUT {
                return fail("LIMIT", "Превышено ограничение объёма задания", 2);
            }
        }
        match exchange(&mut stream, &args, &input).await {
            Ok((code, body)) => {
                println!("{body}");
                code.into()
            }
            Err(_) => fail(
                DISCONNECTED,
                "Связь с редактором прервана. Проверьте статус задания перед повтором.",
                6,
            ),
        }
    })
}

async fn exchange(
    stream: &mut ClientStream,
    args: &[u8],
    input: &[u8],
) -> io::Result<(u8, String)> {
    wire::send(stream, args).await?;
    wire::send(stream, input).await?;
    let exit = stream.read_u8().await?;
    let payload = wire::receive(stream, wire::MAX_REPLY).await?;
    // The server keeps a Windows pipe alive until the reply has been consumed.
    let _ = stream.write_u8(0).await;
    Ok((
        exit,
        String::from_utf8(payload).map_err(|_| io::ErrorKind::InvalidData)?,
    ))
}

pub fn mcp(root: &Path) -> ExitCode {
    runtime().block_on(async {
        let Ok(stream) = connect(root).await else {
            eprintln!("{OFFLINE} · {HINT}");
            return ExitCode::from(6);
        };
        if relay(stream).await.is_err() {
            eprintln!("{DISCONNECTED} · Связь с редактором прервана. {HINT}");
            return ExitCode::from(6);
        }
        ExitCode::SUCCESS
    })
}

async fn relay(mut stream: ClientStream) -> io::Result<()> {
    stream.write_u8(wire::MCP).await?;
    let (mut reader, mut writer) = tokio::io::split(stream);
    // A runtime-owned blocking stdin read would keep this process alive after
    // the editor exits. A bounded channel also limits input from a slow host.
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    std::thread::Builder::new()
        .name("mcp-stdin".into())
        .spawn(move || {
            let mut input = io::stdin().lock();
            let mut buf = [0; 16384];
            while let Ok(n) = input.read(&mut buf) {
                if n == 0 || tx.blocking_send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        })?;
    let upload = async move {
        while let Some(bytes) = rx.recv().await {
            writer.write_all(&bytes).await?;
        }
        Ok(())
    };
    let download = async move {
        let mut buf = [0; 16384];
        let mut out = io::stdout().lock();
        loop {
            let n = reader.read(&mut buf).await?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            out.write_all(&buf[..n])?;
            out.flush()?;
        }
    };
    tokio::select! {
        result = upload => result,
        result = download => result,
    }
}
