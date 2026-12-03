//! Standalone ADB Host Server (`:5037` smart-socket protocol).
//!
//! Implements 4-hex-length-prefixed framing (`OKAY`/`FAIL`), `host:version`, `host:devices`,
//! `host:devices-l`, `host:transport:<serial>`, `host:transport-any`, `host:track-devices`,
//! `host:forward:...`, `shell:<cmd>`, `exec:<cmd>`, `sync:`, `framebuffer:`, `jdwp`, and `jdwp:<pid>`.

use crate::shell::execute_shell_command;
use crate::sync::handle_sync_stream;
use crate::{encode_adb_framebuffer_v2, resolve_instance_by_serial, AdbBridgeState};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tracing::{debug, info, warn};
use zydra_abi::InstanceController;
use zydra_types::{InstanceId, InstanceProfile, InstanceStatus, ZydraError, ZydraResult};

const ADB_SERVER_VERSION_HEX: &str = "0029"; // ADB protocol version 41

/// Standalone ADB Host Server (`:5037`).
pub struct AdbHostServer {
    controller: Arc<dyn InstanceController>,
    state: Arc<AdbBridgeState>,
}

impl AdbHostServer {
    pub fn new(controller: Arc<dyn InstanceController>, state: Arc<AdbBridgeState>) -> Self {
        Self { controller, state }
    }

    pub async fn serve(
        self: Arc<Self>,
        listener: TcpListener,
        mut shutdown_rx: watch::Receiver<bool>,
    ) -> ZydraResult<()> {
        let local_addr = listener.local_addr()?;
        info!(addr = %local_addr, "ADB host server (:5037 mode) listening");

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
                                if let Err(err) = server.handle_client(stream).await {
                                    debug!(peer = %peer, error = %err, "ADB host client closed");
                                }
                            });
                        }
                        Err(err) => {
                            warn!(error = %err, "ADB host accept error");
                        }
                    }
                }
            }
        }
        Ok(())
    }

    async fn handle_client(&self, mut stream: TcpStream) -> ZydraResult<()> {
        let mut selected_instance: Option<InstanceId> = None;

        loop {
            let Some(request) = read_smart_packet(&mut stream).await? else {
                return Ok(());
            };
            debug!(req = %request, "ADB smart-socket request");

            // Handle `host-serial:<serial>:<subcmd>` prefix transparently.
            if let Some(rest) = request.strip_prefix("host-serial:") {
                if let Some((serial, subcmd)) = rest.split_once(':') {
                    match resolve_instance_by_serial(&self.controller, serial).await {
                        Ok(profile) => {
                            let handled = self
                                .handle_host_command(&mut stream, subcmd, Some(&profile))
                                .await?;
                            if handled {
                                return Ok(());
                            }
                        }
                        Err(err) => {
                            write_fail(&mut stream, &err.to_string()).await?;
                            return Ok(());
                        }
                    }
                } else {
                    write_fail(&mut stream, "malformed host-serial request").await?;
                    return Ok(());
                }
                continue;
            }

            if let Some(subcmd) = request.strip_prefix("host:") {
                if let Some(target_serial) = subcmd.strip_prefix("transport:") {
                    match resolve_instance_by_serial(&self.controller, target_serial).await {
                        Ok(profile) => {
                            selected_instance = Some(profile.id);
                            write_okay(&mut stream).await?;
                            continue;
                        }
                        Err(err) => {
                            write_fail(&mut stream, &err.to_string()).await?;
                            return Ok(());
                        }
                    }
                }
                if matches!(
                    subcmd,
                    "transport-any" | "transport-local" | "transport-usb"
                ) {
                    match self.resolve_any_running_instance().await {
                        Ok(profile) => {
                            selected_instance = Some(profile.id);
                            write_okay(&mut stream).await?;
                            continue;
                        }
                        Err(err) => {
                            write_fail(&mut stream, &err.to_string()).await?;
                            return Ok(());
                        }
                    }
                }

                let _ = self.handle_host_command(&mut stream, subcmd, None).await?;
                return Ok(());
            }

            // Device service request (requires a selected transport or single running instance fallback).
            let profile = match &selected_instance {
                Some(id) => self.controller.get_instance(id.as_str()).await,
                None => self.resolve_any_running_instance().await,
            };

            let profile = match profile {
                Ok(p) => p,
                Err(err) => {
                    write_fail(&mut stream, &err.to_string()).await?;
                    return Ok(());
                }
            };

            self.handle_device_service(&mut stream, &profile, &request)
                .await?;
            return Ok(());
        }
    }

    async fn resolve_any_running_instance(&self) -> ZydraResult<InstanceProfile> {
        let all = self.controller.list_instances().await?;
        if let Some(running) = all.iter().find(|p| {
            matches!(
                p.status,
                InstanceStatus::Running | InstanceStatus::Headless
            )
        }) {
            return Ok(running.clone());
        }
        all.into_iter()
            .next()
            .ok_or_else(|| ZydraError::NotFound("no Zydra devices/emulators found".into()))
    }

    async fn handle_host_command(
        &self,
        stream: &mut TcpStream,
        subcmd: &str,
        scoped_profile: Option<&InstanceProfile>,
    ) -> ZydraResult<bool> {
        match subcmd {
            "version" => {
                write_okay_payload(stream, ADB_SERVER_VERSION_HEX.as_bytes()).await?;
                Ok(true)
            }
            "devices" => {
                let body = self.format_devices(false).await?;
                write_okay_payload(stream, body.as_bytes()).await?;
                Ok(true)
            }
            "devices-l" => {
                let body = self.format_devices(true).await?;
                write_okay_payload(stream, body.as_bytes()).await?;
                Ok(true)
            }
            "track-devices" => {
                write_okay(stream).await?;
                let mut last = self.format_devices(false).await?;
                write_hex_payload(stream, last.as_bytes()).await?;
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                    let current = self.format_devices(false).await.unwrap_or_default();
                    if current != last {
                        if write_hex_payload(stream, current.as_bytes()).await.is_err() {
                            break;
                        }
                        last = current;
                    }
                }
                Ok(true)
            }
            "list-forward" => {
                let body = self.state.list_forwards_text();
                write_okay_payload(stream, body.as_bytes()).await?;
                Ok(true)
            }
            "killforward-all" => {
                self.state.kill_all_forwards();
                write_okay(stream).await?;
                Ok(true)
            }
            "kill" => {
                write_okay(stream).await?;
                Ok(true)
            }
            "get-state" => {
                let profile = match scoped_profile {
                    Some(p) => p.clone(),
                    None => self.resolve_any_running_instance().await?,
                };
                let state_str = device_state_str(profile.status);
                write_okay_payload(stream, state_str.as_bytes()).await?;
                Ok(true)
            }
            "get-serialno" => {
                let profile = match scoped_profile {
                    Some(p) => p.clone(),
                    None => self.resolve_any_running_instance().await?,
                };
                write_okay_payload(stream, profile.identity.serial.as_bytes()).await?;
                Ok(true)
            }
            _ if subcmd.starts_with("forward:") => {
                let spec = subcmd.trim_start_matches("forward:");
                let profile = match scoped_profile {
                    Some(p) => p.clone(),
                    None => self.resolve_any_running_instance().await?,
                };
                match self.setup_forward(&profile, spec).await {
                    Ok(bound_port_str) => {
                        if let Some(port_s) = bound_port_str {
                            write_okay(stream).await?;
                            write_okay_payload(stream, port_s.as_bytes()).await?;
                        } else {
                            write_okay(stream).await?;
                            write_okay(stream).await?;
                        }
                    }
                    Err(err) => {
                        write_fail(stream, &err.to_string()).await?;
                    }
                }
                Ok(true)
            }
            _ if subcmd.starts_with("killforward:") => {
                let local = subcmd.trim_start_matches("killforward:");
                self.state.kill_forward(local);
                write_okay(stream).await?;
                Ok(true)
            }
            other => {
                write_fail(stream, &format!("unsupported host service '{}'", other)).await?;
                Ok(true)
            }
        }
    }

    async fn setup_forward(
        &self,
        profile: &InstanceProfile,
        spec: &str,
    ) -> ZydraResult<Option<String>> {
        // Format: [norebind:]<local>;<remote>
        let spec = spec.strip_prefix("norebind:").unwrap_or(spec);
        let (local, remote) = spec.split_once(';').ok_or_else(|| {
            ZydraError::Protocol(format!("invalid forward specification '{}'", spec))
        })?;
        let local_port: u16 = local
            .strip_prefix("tcp:")
            .ok_or_else(|| ZydraError::Usage(format!("unsupported local forward '{}'", local)))?
            .parse()
            .map_err(|_| ZydraError::Usage(format!("invalid local port '{}'", local)))?;

        let target_port: u16 = if let Some(p) = remote.strip_prefix("tcp:") {
            p.parse()
                .map_err(|_| ZydraError::Usage(format!("invalid remote port '{}'", remote)))?
        } else if remote.starts_with("jdwp:") {
            profile.jdwp_port.ok_or_else(|| {
                ZydraError::Runtime(format!(
                    "instance '{}' does not have an active JDWP port",
                    profile.name
                ))
            })?
        } else {
            return Err(ZydraError::Usage(format!(
                "unsupported remote forward target '{}'",
                remote
            )));
        };

        let listener = TcpListener::bind(("127.0.0.1", local_port)).await?;
        let bound_port = listener.local_addr()?.port();
        let actual_local = format!("tcp:{}", bound_port);
        let serial = profile.identity.serial.clone();
        let remote_owned = remote.to_string();

        let task = tokio::spawn(async move {
            while let Ok((mut inbound, _)) = listener.accept().await {
                tokio::spawn(async move {
                    if let Ok(mut outbound) =
                        TcpStream::connect(("127.0.0.1", target_port)).await
                    {
                        let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
                    }
                });
            }
        });

        self.state
            .register_forward(serial, actual_local, remote_owned, task);

        if local_port == 0 {
            Ok(Some(bound_port.to_string()))
        } else {
            Ok(None)
        }
    }

    async fn format_devices(&self, long: bool) -> ZydraResult<String> {
        let instances = self.controller.list_instances().await?;
        let mut out = String::new();
        for (idx, p) in instances.iter().enumerate() {
            let state = device_state_str(p.status);
            if state == "stopped" {
                continue;
            }
            if long {
                let model = p.identity.model.replace(' ', "_");
                out.push_str(&format!(
                    "{:<22} {} product:{} model:{} device:{} transport_id:{}\n",
                    p.identity.serial,
                    state,
                    p.identity.product,
                    model,
                    p.identity.device,
                    idx + 1
                ));
            } else {
                out.push_str(&format!("{}\t{}\n", p.identity.serial, state));
            }
        }
        Ok(out)
    }

    async fn handle_device_service(
        &self,
        stream: &mut TcpStream,
        profile: &InstanceProfile,
        service: &str,
    ) -> ZydraResult<()> {
        if let Some(cmd) = parse_shell_service(service) {
            write_okay(stream).await?;
            if cmd.is_empty() {
                // Interactive shell loop
                let (r, mut w) = stream.split();
                let mut reader = BufReader::new(r);
                let mut line = String::new();
                while reader.read_line(&mut line).await? > 0 {
                    let trimmed = line.trim();
                    if trimmed == "exit" {
                        break;
                    }
                    let out =
                        execute_shell_command(&self.controller, &self.state, profile, trimmed)
                            .await?;
                    w.write_all(&out).await?;
                    w.flush().await?;
                    line.clear();
                }
            } else {
                let out =
                    execute_shell_command(&self.controller, &self.state, profile, cmd).await?;
                stream.write_all(&out).await?;
                stream.flush().await?;
            }
            return Ok(());
        }

        if service == "sync:" {
            write_okay(stream).await?;
            handle_sync_stream(stream, &profile.rootfs_dir).await?;
            return Ok(());
        }

        if service == "framebuffer:" {
            write_okay(stream).await?;
            let fb = encode_adb_framebuffer_v2(&self.controller, profile).await?;
            stream.write_all(&fb).await?;
            stream.flush().await?;
            return Ok(());
        }

        if service == "jdwp" || service == "track-jdwp" {
            write_okay(stream).await?;
            let metrics = self.controller.instance_metrics(profile.id.as_str()).await?;
            let pid_str = metrics
                .pid
                .map(|p| format!("{}\n", p))
                .unwrap_or_else(|| "1000\n".to_string());
            if service == "track-jdwp" {
                write_hex_payload(stream, pid_str.as_bytes()).await?;
            } else {
                stream.write_all(pid_str.as_bytes()).await?;
                stream.flush().await?;
            }
            return Ok(());
        }

        if let Some(_pid) = service.strip_prefix("jdwp:") {
            write_okay(stream).await?;
            if let Some(jdwp_port) = profile.jdwp_port {
                if let Ok(mut upstream) = TcpStream::connect(("127.0.0.1", jdwp_port)).await {
                    let _ = tokio::io::copy_bidirectional(stream, &mut upstream).await;
                    return Ok(());
                }
            }
            // Fallback JDWP-Handshake responder when no live JDWP backend is bound on jdwp_port.
            let mut hs = [0u8; 14];
            if stream.read_exact(&mut hs).await.is_ok() && &hs == b"JDWP-Handshake" {
                let _ = stream.write_all(b"JDWP-Handshake").await;
                let _ = stream.flush().await;
            }
            return Ok(());
        }

        if let Some(port_str) = service.strip_prefix("tcp:") {
            if let Ok(port) = port_str.parse::<u16>() {
                match TcpStream::connect(("127.0.0.1", port)).await {
                    Ok(mut upstream) => {
                        write_okay(stream).await?;
                        let _ = tokio::io::copy_bidirectional(stream, &mut upstream).await;
                    }
                    Err(err) => {
                        write_fail(stream, &format!("cannot connect tcp:{}: {}", port, err))
                            .await?;
                    }
                }
                return Ok(());
            }
        }

        write_fail(stream, &format!("unsupported device service '{}'", service)).await?;
        Ok(())
    }
}

/// Bind and run the standalone ADB host server on `bind_addr` (e.g. `"127.0.0.1:5037"`).
pub async fn run_adb_host_server(
    controller: Arc<dyn InstanceController>,
    state: Arc<AdbBridgeState>,
    bind_addr: SocketAddr,
    shutdown_rx: watch::Receiver<bool>,
) -> ZydraResult<()> {
    let listener = TcpListener::bind(bind_addr).await?;
    let server = Arc::new(AdbHostServer::new(controller, state));
    server.serve(listener, shutdown_rx).await
}

fn device_state_str(status: InstanceStatus) -> &'static str {
    match status {
        InstanceStatus::Running | InstanceStatus::Headless => "device",
        InstanceStatus::Starting | InstanceStatus::Paused => "offline",
        InstanceStatus::Stopped | InstanceStatus::Error => "stopped",
    }
}

pub(crate) fn parse_shell_service(service: &str) -> Option<&str> {
    if let Some(cmd) = service.strip_prefix("shell:") {
        return Some(cmd);
    }
    if let Some(cmd) = service.strip_prefix("exec:") {
        return Some(cmd);
    }
    if service.starts_with("shell,") {
        if let Some((_, cmd)) = service.split_once(':') {
            return Some(cmd);
        }
    }
    None
}

/// Read a 4-hex-length-prefixed ADB smart-socket request. Returns `Ok(None)` on clean EOF.
pub async fn read_smart_packet(stream: &mut TcpStream) -> ZydraResult<Option<String>> {
    let mut len_hex = [0u8; 4];
    match stream.read_exact(&mut len_hex).await {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(ZydraError::Io(err)),
    }
    let len_str = std::str::from_utf8(&len_hex)
        .map_err(|_| ZydraError::Protocol("invalid smart-socket length prefix".into()))?;
    let len = usize::from_str_radix(len_str, 16)
        .map_err(|_| ZydraError::Protocol(format!("invalid hex length '{}'", len_str)))?;
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf).await?;
    let text = String::from_utf8(buf)
        .map_err(|err| ZydraError::Protocol(format!("invalid UTF-8 smart-socket body: {}", err)))?;
    Ok(Some(text))
}

pub async fn write_okay(stream: &mut TcpStream) -> ZydraResult<()> {
    stream.write_all(b"OKAY").await?;
    stream.flush().await?;
    Ok(())
}

pub async fn write_fail(stream: &mut TcpStream, reason: &str) -> ZydraResult<()> {
    let bytes = reason.as_bytes();
    let len = bytes.len().min(0xFFFF);
    let header = format!("FAIL{:04x}", len);
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(&bytes[..len]).await?;
    stream.flush().await?;
    Ok(())
}

pub async fn write_hex_payload(stream: &mut TcpStream, payload: &[u8]) -> ZydraResult<()> {
    let len = payload.len().min(0xFFFF);
    let header = format!("{:04x}", len);
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(&payload[..len]).await?;
    stream.flush().await?;
    Ok(())
}

pub async fn write_okay_payload(stream: &mut TcpStream, payload: &[u8]) -> ZydraResult<()> {
    let len = payload.len().min(0xFFFF);
    let header = format!("OKAY{:04x}", len);
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(&payload[..len]).await?;
    stream.flush().await?;
    Ok(())
}
