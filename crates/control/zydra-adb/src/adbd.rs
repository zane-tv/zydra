//! Per-instance Virtual `adbd` TCP Server (`127.0.0.1:5555+`).
//!
//! Speaks the binary 24-byte ADB transport protocol (`A_CNXN`, `A_OPEN`, `A_OKAY`, `A_WRTE`, `A_CLSE`)
//! so stock Android `adb connect 127.0.0.1:5555` works directly without modifications.

use crate::host_server::parse_shell_service;
use crate::shell::execute_shell_command;
use crate::sync::handle_sync_stream;
use crate::{encode_adb_framebuffer_v2, AdbBridgeState};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tracing::{debug, info, warn};
use zydra_abi::InstanceController;
use zydra_types::{InstanceId, ZydraError, ZydraResult};

pub const A_SYNC: u32 = 0x434e_5953; // "SYNC"
pub const A_CNXN: u32 = 0x4e58_4e43; // "CNXN"
pub const A_AUTH: u32 = 0x4854_5541; // "AUTH"
pub const A_OPEN: u32 = 0x4e45_504f; // "OPEN"
pub const A_OKAY: u32 = 0x5941_4b4f; // "OKAY"
pub const A_CLSE: u32 = 0x4553_4c43; // "CLSE"
pub const A_WRTE: u32 = 0x4554_5257; // "WRTE"

pub const ADB_PROTOCOL_VERSION: u32 = 0x0100_0000;
pub const ADB_MAX_PAYLOAD: u32 = 256 * 1024;

/// Binary 24-byte ADB transport packet + payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbPacket {
    pub command: u32,
    pub arg0: u32,
    pub arg1: u32,
    pub payload: Vec<u8>,
}

impl AdbPacket {
    pub fn new(command: u32, arg0: u32, arg1: u32, payload: Vec<u8>) -> Self {
        Self {
            command,
            arg0,
            arg1,
            payload,
        }
    }

    /// Standard ADB payload checksum (wrapping sum of all payload bytes).
    pub fn payload_checksum(payload: &[u8]) -> u32 {
        payload
            .iter()
            .fold(0u32, |acc, &b| acc.wrapping_add(b as u32))
    }

    pub fn encode(&self) -> Vec<u8> {
        let data_len = self.payload.len() as u32;
        let data_check = Self::payload_checksum(&self.payload);
        let magic = self.command ^ 0xFFFF_FFFF;

        let mut out = Vec::with_capacity(24 + self.payload.len());
        out.extend_from_slice(&self.command.to_le_bytes());
        out.extend_from_slice(&self.arg0.to_le_bytes());
        out.extend_from_slice(&self.arg1.to_le_bytes());
        out.extend_from_slice(&data_len.to_le_bytes());
        out.extend_from_slice(&data_check.to_le_bytes());
        out.extend_from_slice(&magic.to_le_bytes());
        out.extend_from_slice(&self.payload);
        out
    }

    pub async fn read_from<R: AsyncRead + Unpin>(reader: &mut R) -> ZydraResult<Option<Self>> {
        let mut hdr = [0u8; 24];
        match reader.read_exact(&mut hdr).await {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(err) => return Err(ZydraError::Io(err)),
        }

        let command = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let arg0 = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        let arg1 = u32::from_le_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]);
        let data_len = u32::from_le_bytes([hdr[12], hdr[13], hdr[14], hdr[15]]) as usize;
        let _data_check = u32::from_le_bytes([hdr[16], hdr[17], hdr[18], hdr[19]]);
        let magic = u32::from_le_bytes([hdr[20], hdr[21], hdr[22], hdr[23]]);

        if magic != (command ^ 0xFFFF_FFFF) {
            return Err(ZydraError::Protocol(format!(
                "invalid ADB packet magic: cmd=0x{:08x} magic=0x{:08x}",
                command, magic
            )));
        }
        if data_len > (16 * 1024 * 1024) {
            return Err(ZydraError::Protocol(format!(
                "ADB packet payload too large: {} bytes",
                data_len
            )));
        }

        let mut payload = vec![0u8; data_len];
        if data_len > 0 {
            reader.read_exact(&mut payload).await?;
        }

        Ok(Some(Self {
            command,
            arg0,
            arg1,
            payload,
        }))
    }

    pub async fn write_to<W: AsyncWrite + Unpin>(&self, writer: &mut W) -> ZydraResult<()> {
        writer.write_all(&self.encode()).await?;
        writer.flush().await?;
        Ok(())
    }
}

/// Per-instance virtual `adbd` TCP server (`127.0.0.1:5555+`).
pub struct VirtualAdbdServer {
    controller: Arc<dyn InstanceController>,
    state: Arc<AdbBridgeState>,
    instance_id: InstanceId,
}

impl VirtualAdbdServer {
    pub fn new(
        controller: Arc<dyn InstanceController>,
        state: Arc<AdbBridgeState>,
        instance_id: InstanceId,
    ) -> Self {
        Self {
            controller,
            state,
            instance_id,
        }
    }

    pub async fn serve(
        self: Arc<Self>,
        listener: TcpListener,
        mut shutdown_rx: watch::Receiver<bool>,
    ) -> ZydraResult<()> {
        let local_addr = listener.local_addr()?;
        info!(
            instance_id = %self.instance_id,
            addr = %local_addr,
            "Virtual adbd TCP server listening"
        );

        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                accept = listener.accept() => {
                    match accept {
                        Ok((stream, peer)) => {
                            let server = Arc::clone(&self);
                            tokio::spawn(async move {
                                if let Err(err) = server.handle_connection(stream).await {
                                    debug!(peer = %peer, error = %err, "Virtual adbd peer closed");
                                }
                            });
                        }
                        Err(err) => {
                            warn!(error = %err, "Virtual adbd accept error");
                        }
                    }
                }
            }
        }
        Ok(())
    }

    async fn handle_connection(&self, stream: TcpStream) -> ZydraResult<()> {
        let (mut reader, mut writer) = stream.into_split();
        let (tx, mut rx) = mpsc::channel::<AdbPacket>(64);

        let writer_task = tokio::spawn(async move {
            while let Some(pkt) = rx.recv().await {
                if pkt.write_to(&mut writer).await.is_err() {
                    break;
                }
            }
        });

        let mut next_local_id: u32 = 1;
        let mut max_payload: usize = ADB_MAX_PAYLOAD as usize;
        // Map local_id -> duplex write half for streaming services like `sync:`
        let mut open_streams: HashMap<u32, tokio::io::WriteHalf<tokio::io::DuplexStream>> =
            HashMap::new();

        while let Some(pkt) = AdbPacket::read_from(&mut reader).await? {
            match pkt.command {
                A_CNXN => {
                    if pkt.arg1 > 0 {
                        max_payload = (pkt.arg1 as usize).min(ADB_MAX_PAYLOAD as usize).max(4096);
                    }
                    let profile = self
                        .controller
                        .get_instance(self.instance_id.as_str())
                        .await?;
                    let banner = format!(
                        "device::ro.product.name={};ro.product.model={};ro.product.device={};features=shell_v2,cmd,stat_v2\0",
                        profile.identity.product,
                        profile.identity.model,
                        profile.identity.device
                    );
                    let reply = AdbPacket::new(
                        A_CNXN,
                        ADB_PROTOCOL_VERSION,
                        max_payload as u32,
                        banner.into_bytes(),
                    );
                    let _ = tx.send(reply).await;
                }
                A_AUTH => {
                    // Accept local host without requiring RSA challenge.
                    let profile = self
                        .controller
                        .get_instance(self.instance_id.as_str())
                        .await?;
                    let banner = format!(
                        "device::ro.product.name={};ro.product.model={};ro.product.device={}\0",
                        profile.identity.product,
                        profile.identity.model,
                        profile.identity.device
                    );
                    let reply = AdbPacket::new(
                        A_CNXN,
                        ADB_PROTOCOL_VERSION,
                        max_payload as u32,
                        banner.into_bytes(),
                    );
                    let _ = tx.send(reply).await;
                }
                A_OPEN => {
                    let remote_id = pkt.arg0;
                    let local_id = next_local_id;
                    next_local_id = next_local_id.wrapping_add(1).max(1);

                    let raw_dest = String::from_utf8_lossy(&pkt.payload);
                    let dest = raw_dest.trim_end_matches('\0').to_string();
                    debug!(local_id, remote_id, dest = %dest, "adbd A_OPEN");

                    let profile = self
                        .controller
                        .get_instance(self.instance_id.as_str())
                        .await?;

                    // Acknowledge channel open
                    let _ = tx
                        .send(AdbPacket::new(A_OKAY, local_id, remote_id, Vec::new()))
                        .await;

                    if dest == "sync:" {
                        let (bridge_stream, sync_stream) = tokio::io::duplex(64 * 1024);
                        let (mut bridge_read, bridge_write) = tokio::io::split(bridge_stream);
                        open_streams.insert(local_id, bridge_write);

                        let rootfs = profile.rootfs_dir.clone();
                        tokio::spawn(async move {
                            let _ = handle_sync_stream(sync_stream, &rootfs).await;
                        });

                        let tx_out = tx.clone();
                        let chunk_limit = max_payload;
                        tokio::spawn(async move {
                            let mut buf = vec![0u8; chunk_limit.min(64 * 1024)];
                            loop {
                                match bridge_read.read(&mut buf).await {
                                    Ok(0) | Err(_) => {
                                        let _ = tx_out
                                            .send(AdbPacket::new(
                                                A_CLSE,
                                                local_id,
                                                remote_id,
                                                Vec::new(),
                                            ))
                                            .await;
                                        break;
                                    }
                                    Ok(n) => {
                                        let _ = tx_out
                                            .send(AdbPacket::new(
                                                A_WRTE,
                                                local_id,
                                                remote_id,
                                                buf[..n].to_vec(),
                                            ))
                                            .await;
                                    }
                                }
                            }
                        });
                    } else {
                        let controller = Arc::clone(&self.controller);
                        let state = Arc::clone(&self.state);
                        let tx_out = tx.clone();
                        let chunk_limit = max_payload;
                        tokio::spawn(async move {
                            let output = if let Some(cmd) = parse_shell_service(&dest) {
                                execute_shell_command(&controller, &state, &profile, cmd)
                                    .await
                                    .unwrap_or_else(|e| format!("{}\n", e).into_bytes())
                            } else if dest == "framebuffer:" {
                                encode_adb_framebuffer_v2(&controller, &profile)
                                    .await
                                    .unwrap_or_default()
                            } else if dest == "jdwp" {
                                controller
                                    .instance_metrics(profile.id.as_str())
                                    .await
                                    .ok()
                                    .and_then(|m| m.pid)
                                    .map(|p| format!("{}\n", p).into_bytes())
                                    .unwrap_or_else(|| b"1000\n".to_vec())
                            } else {
                                format!("unsupported adbd service '{}'\n", dest).into_bytes()
                            };

                            for chunk in output.chunks(chunk_limit) {
                                let _ = tx_out
                                    .send(AdbPacket::new(
                                        A_WRTE,
                                        local_id,
                                        remote_id,
                                        chunk.to_vec(),
                                    ))
                                    .await;
                            }
                            let _ = tx_out
                                .send(AdbPacket::new(A_CLSE, local_id, remote_id, Vec::new()))
                                .await;
                        });
                    }
                }
                A_WRTE => {
                    let remote_id = pkt.arg0;
                    let local_id = pkt.arg1;
                    if let Some(writer_half) = open_streams.get_mut(&local_id) {
                        let _ = writer_half.write_all(&pkt.payload).await;
                        let _ = writer_half.flush().await;
                    }
                    let _ = tx
                        .send(AdbPacket::new(A_OKAY, local_id, remote_id, Vec::new()))
                        .await;
                }
                A_OKAY => {
                    // Flow-control ack from client.
                }
                A_CLSE => {
                    let local_id = pkt.arg1;
                    open_streams.remove(&local_id);
                }
                A_SYNC => {
                    let _ = tx
                        .send(AdbPacket::new(A_SYNC, pkt.arg0, pkt.arg1, Vec::new()))
                        .await;
                }
                other => {
                    debug!(cmd = format!("0x{:08x}", other), "ignoring unknown ADB command");
                }
            }
        }

        drop(tx);
        let _ = writer_task.await;
        Ok(())
    }
}

/// Bind and run a per-instance virtual `adbd` TCP server on `bind_addr` (e.g. `127.0.0.1:5555`).
pub async fn run_virtual_adbd(
    controller: Arc<dyn InstanceController>,
    state: Arc<AdbBridgeState>,
    instance_id: InstanceId,
    bind_addr: SocketAddr,
    shutdown_rx: watch::Receiver<bool>,
) -> ZydraResult<()> {
    let listener = TcpListener::bind(bind_addr).await?;
    let server = Arc::new(VirtualAdbdServer::new(controller, state, instance_id));
    server.serve(listener, shutdown_rx).await
}
