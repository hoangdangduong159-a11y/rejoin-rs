// path: crates/rj-ipc/src/framing.rs
// context: Rust 2021 / rj-ipc / length-prefixed framing / 64-bit AArch64 Android / Rejoin RS v5.0

use std::io;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const MAX_IPC_FRAME_BYTES: usize = 2 * 1024 * 1024;

pub async fn write_frame<W: AsyncWriteExt + Unpin>(writer: &mut W, payload: &[u8]) -> io::Result<()> {
    if payload.is_empty() || payload.len() > MAX_IPC_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "ipc_frame_size_invalid",
        ));
    }
    let len = payload.len() as u32;
    writer.write_all(&len.to_be_bytes()).await?;
    writer.write_all(payload).await?;
    writer.flush().await
}

pub async fn read_frame<R: AsyncReadExt + Unpin>(reader: &mut R) -> io::Result<Vec<u8>> {
    let mut hdr = [0u8; 4];
    reader.read_exact(&mut hdr).await?;
    let len = u32::from_be_bytes(hdr) as usize;
    if len == 0 || len > MAX_IPC_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ipc_frame_size_invalid",
        ));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn framing_round_trip_and_bounds() {
        let mut buf = Vec::new();
        write_frame(&mut buf, br#"{"cmd":"ping"}"#)
            .await
            .expect("write");
        let mut slice = buf.as_slice();
        let out = read_frame(&mut slice).await.expect("read");
        assert_eq!(out, br#"{"cmd":"ping"}"#);

        let mut empty = Vec::new();
        assert!(write_frame(&mut empty, b"").await.is_err());

        let bad_hdr = (MAX_IPC_FRAME_BYTES as u32 + 1).to_be_bytes();
        let mut bad_slice = bad_hdr.as_slice();
        assert!(read_frame(&mut bad_slice).await.is_err());
    }
}
