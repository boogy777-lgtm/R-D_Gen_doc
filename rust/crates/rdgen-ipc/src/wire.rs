//! Versioned negotiation. MCP data after the preface is ordinary JSON-RPC.
//! A CLI call is one bounded argv frame and one binary stdin frame.
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const VERSION: &[u8; 4] = b"RD01";
pub const MCP: u8 = 1;
pub const CLI: u8 = 2;
pub const MAX_ARGS: usize = 128 * 1024;
pub const MAX_INPUT: usize = 1024 * 1024;
pub const MAX_REPLY: usize = 256 * 1024;

pub async fn receive(reader: &mut (impl AsyncRead + Unpin), max: usize) -> io::Result<Vec<u8>> {
    let len = reader.read_u32().await? as usize;
    if len > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut payload = vec![0; len];
    reader.read_exact(&mut payload).await?;
    Ok(payload)
}

pub async fn send(writer: &mut (impl AsyncWrite + Unpin), payload: &[u8]) -> io::Result<()> {
    let len = u32::try_from(payload.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
    writer.write_u32(len).await?;
    writer.write_all(payload).await
}
