//! ADB `sync:` binary file transfer protocol (`STAT`, `LIST`, `SEND`, `RECV`, `DATA`, `DONE`, `QUIT`)
//! operating safely inside an instance's jailed `rootfs_dir`.

use crate::resolve_jailed_path;
use std::path::Path;
use std::time::UNIX_EPOCH;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zydra_types::{ZydraError, ZydraResult};

pub const SYNC_MAX_DATA: usize = 64 * 1024;

/// Serve an ADB `sync:` session over an async bidirectional byte stream.
pub async fn handle_sync_stream<S>(mut stream: S, rootfs_dir: &Path) -> ZydraResult<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut header = [0u8; 8];
    loop {
        match stream.read_exact(&mut header).await {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(err) => return Err(ZydraError::Io(err)),
        }

        let cmd = &header[0..4];
        let arg = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;

        match cmd {
            b"STAT" => {
                let path = read_sync_string(&mut stream, arg).await?;
                let host = resolve_jailed_path(rootfs_dir, &path);
                let (mode, size, mtime) = stat_host_path(&host);
                let mut resp = [0u8; 16];
                resp[0..4].copy_from_slice(b"STAT");
                resp[4..8].copy_from_slice(&mode.to_le_bytes());
                resp[8..12].copy_from_slice(&size.to_le_bytes());
                resp[12..16].copy_from_slice(&mtime.to_le_bytes());
                stream.write_all(&resp).await?;
                stream.flush().await?;
            }
            b"LIST" => {
                let path = read_sync_string(&mut stream, arg).await?;
                let host = resolve_jailed_path(rootfs_dir, &path);
                if let Ok(rd) = std::fs::read_dir(&host) {
                    let mut entries: Vec<_> = rd.flatten().collect();
                    entries.sort_by_key(|e| e.file_name());
                    for entry in entries {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        let (mode, size, mtime) = stat_host_path(&entry.path());
                        let name_bytes = name.as_bytes();
                        let mut dent = Vec::with_capacity(20 + name_bytes.len());
                        dent.extend_from_slice(b"DENT");
                        dent.extend_from_slice(&mode.to_le_bytes());
                        dent.extend_from_slice(&size.to_le_bytes());
                        dent.extend_from_slice(&mtime.to_le_bytes());
                        dent.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
                        dent.extend_from_slice(name_bytes);
                        stream.write_all(&dent).await?;
                    }
                }
                let mut done = [0u8; 20];
                done[0..4].copy_from_slice(b"DONE");
                stream.write_all(&done).await?;
                stream.flush().await?;
            }
            b"SEND" => {
                let spec = read_sync_string(&mut stream, arg).await?;
                let remote_path = spec.split(',').next().unwrap_or(&spec);
                let host = resolve_jailed_path(rootfs_dir, remote_path);
                if let Some(parent) = host.parent() {
                    if let Err(err) = std::fs::create_dir_all(parent) {
                        write_sync_fail(&mut stream, &format!("mkdir failed: {}", err)).await?;
                        continue;
                    }
                }

                let mut file_data = Vec::new();
                let mut chunk_hdr = [0u8; 8];
                let mut send_failed = false;
                loop {
                    stream.read_exact(&mut chunk_hdr).await?;
                    let sub = &chunk_hdr[0..4];
                    let len_or_mtime =
                        u32::from_le_bytes([chunk_hdr[4], chunk_hdr[5], chunk_hdr[6], chunk_hdr[7]])
                            as usize;
                    match sub {
                        b"DATA" => {
                            let mut buf = vec![0u8; len_or_mtime];
                            stream.read_exact(&mut buf).await?;
                            file_data.extend_from_slice(&buf);
                        }
                        b"DONE" => {
                            break;
                        }
                        _ => {
                            write_sync_fail(&mut stream, "unexpected sync chunk during SEND")
                                .await?;
                            send_failed = true;
                            break;
                        }
                    }
                }
                if send_failed {
                    continue;
                }

                match std::fs::write(&host, &file_data) {
                    Ok(()) => {
                        let mut okay = [0u8; 8];
                        okay[0..4].copy_from_slice(b"OKAY");
                        stream.write_all(&okay).await?;
                        stream.flush().await?;
                    }
                    Err(err) => {
                        write_sync_fail(&mut stream, &format!("write failed: {}", err)).await?;
                    }
                }
            }
            b"RECV" => {
                let path = read_sync_string(&mut stream, arg).await?;
                let host = resolve_jailed_path(rootfs_dir, &path);
                match std::fs::read(&host) {
                    Ok(bytes) => {
                        for chunk in bytes.chunks(SYNC_MAX_DATA) {
                            let mut hdr = [0u8; 8];
                            hdr[0..4].copy_from_slice(b"DATA");
                            hdr[4..8].copy_from_slice(&(chunk.len() as u32).to_le_bytes());
                            stream.write_all(&hdr).await?;
                            stream.write_all(chunk).await?;
                        }
                        let mut done = [0u8; 8];
                        done[0..4].copy_from_slice(b"DONE");
                        stream.write_all(&done).await?;
                        stream.flush().await?;
                    }
                    Err(err) => {
                        write_sync_fail(&mut stream, &format!("No such file: {}", err)).await?;
                    }
                }
            }
            b"QUIT" => {
                return Ok(());
            }
            _ => {
                write_sync_fail(&mut stream, "unsupported sync command").await?;
                return Ok(());
            }
        }
    }
}

async fn read_sync_string<R: AsyncRead + Unpin>(reader: &mut R, len: usize) -> ZydraResult<String> {
    if len > 65_536 {
        return Err(ZydraError::Protocol(format!(
            "sync path length {} exceeds limit",
            len
        )));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    String::from_utf8(buf)
        .map_err(|err| ZydraError::Protocol(format!("invalid UTF-8 in sync path: {}", err)))
}

async fn write_sync_fail<W: AsyncWrite + Unpin>(writer: &mut W, msg: &str) -> ZydraResult<()> {
    let bytes = msg.as_bytes();
    let mut hdr = [0u8; 8];
    hdr[0..4].copy_from_slice(b"FAIL");
    hdr[4..8].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
    writer.write_all(&hdr).await?;
    writer.write_all(bytes).await?;
    writer.flush().await?;
    Ok(())
}

fn stat_host_path(path: &Path) -> (u32, u32, u32) {
    let Ok(meta) = std::fs::metadata(path) else {
        return (0, 0, 0);
    };
    let mode: u32 = if meta.is_dir() {
        0o040755
    } else if meta.is_file() {
        0o100644
    } else {
        0
    };
    let size = meta.len().min(u32::MAX as u64) as u32;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs().min(u32::MAX as u64) as u32)
        .unwrap_or(0);
    (mode, size, mtime)
}
