//! `zydra-client` — Async Unix domain socket JSON-RPC 2.0 client implementing `InstanceController`.
//!
//! Performs an automatic `hello` handshake on connect, tracks monotonic JSON-RPC request IDs,
//! enforces bounded response frames, and decodes structured `ZydraError` codes.

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::UnixStream;
use tokio::sync::Mutex;
use tracing::debug;
use zydra_abi::InstanceController;
use zydra_proto::{
    default_socket_path, methods, CloneInstanceParams, CreateInstanceParams, DaemonStatus,
    HelloParams, HelloResult, InstallPackageParams, JsonRpcError, JsonRpcRequest, JsonRpcResponse,
    LeaseAcquireParams, ScreenCaptureResult, StartInstanceParams, SurfaceDescriptor,
    MAX_RPC_LINE_BYTES, PROTOCOL_VERSION,
};
use zydra_types::{
    DeviceIdentity, GpsPoint, HookSpec, HttpTrafficEntry, InputEvent, InstalledPackage,
    InstanceMetrics, InstanceProfile, LeaseInfo, LogEntry, NetworkProfile, RamBudgetStatus,
    SensorState, SnapshotInfo, UiNode, ZydraError, ZydraResult,
};

struct RpcConnection {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
}

/// Async JSON-RPC 2.0 client for `zydrad` over a Unix domain socket.
#[derive(Clone)]
pub struct ZydraClient {
    socket_path: PathBuf,
    client_name: String,
    next_id: Arc<AtomicU64>,
    conn: Arc<Mutex<Option<RpcConnection>>>,
    hello: Arc<Mutex<Option<HelloResult>>>,
}

impl ZydraClient {
    /// Connect to `zydrad` at the specified Unix domain socket path and perform the `hello` handshake.
    pub async fn connect(socket_path: impl Into<PathBuf>) -> ZydraResult<Self> {
        Self::connect_with_name(socket_path, "zydra-client").await
    }

    /// Connect to `zydrad` at the default socket path (`~/.zydra/daemon.sock` or `$ZYDRA_HOME/daemon.sock`).
    pub async fn connect_default() -> ZydraResult<Self> {
        Self::connect(default_socket_path()).await
    }

    /// Connect with a custom client identifier reported in the `hello` handshake.
    pub async fn connect_with_name(
        socket_path: impl Into<PathBuf>,
        client_name: impl Into<String>,
    ) -> ZydraResult<Self> {
        let client = Self {
            socket_path: socket_path.into(),
            client_name: client_name.into(),
            next_id: Arc::new(AtomicU64::new(1)),
            conn: Arc::new(Mutex::new(None)),
            hello: Arc::new(Mutex::new(None)),
        };
        let mut guard = client.conn.lock().await;
        client.ensure_connected_locked(&mut guard).await?;
        drop(guard);
        Ok(client)
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Returns the `HelloResult` received during the most recent handshake.
    pub async fn hello_info(&self) -> Option<HelloResult> {
        self.hello.lock().await.clone()
    }

    async fn ensure_connected_locked(
        &self,
        slot: &mut Option<RpcConnection>,
    ) -> ZydraResult<()> {
        if slot.is_some() {
            return Ok(());
        }

        let stream = UnixStream::connect(&self.socket_path).await.map_err(|err| {
            ZydraError::Network(format!(
                "failed to connect to zydrad at '{}': {}",
                self.socket_path.display(),
                err
            ))
        })?;
        let (read_half, write_half) = stream.into_split();
        let mut conn = RpcConnection {
            reader: BufReader::new(read_half),
            writer: write_half,
        };

        // Perform automatic `hello` handshake.
        let hello_params = serde_json::to_value(HelloParams {
            version: env!("CARGO_PKG_VERSION").to_string(),
            client: self.client_name.clone(),
        })
        .map_err(|err| ZydraError::Internal(format!("serialize hello params: {}", err)))?;

        let raw_hello = self
            .send_on_connection(&mut conn, methods::HELLO, hello_params)
            .await?;
        let hello_res: HelloResult = serde_json::from_value(raw_hello).map_err(|err| {
            ZydraError::Protocol(format!("invalid hello handshake response: {}", err))
        })?;
        if hello_res.protocol != PROTOCOL_VERSION {
            return Err(ZydraError::Protocol(format!(
                "protocol version mismatch: client={}, daemon={}",
                PROTOCOL_VERSION, hello_res.protocol
            )));
        }

        debug!(
            socket = %self.socket_path.display(),
            daemon_pid = hello_res.pid,
            protocol = %hello_res.protocol,
            "connected to zydrad"
        );
        *self.hello.lock().await = Some(hello_res);
        *slot = Some(conn);
        Ok(())
    }

    async fn send_on_connection(
        &self,
        conn: &mut RpcConnection,
        method: &str,
        params: Value,
    ) -> ZydraResult<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let req = JsonRpcRequest::new(id, method, params);
        let mut encoded = serde_json::to_vec(&req)
            .map_err(|err| ZydraError::Internal(format!("serialize JSON-RPC request: {}", err)))?;
        encoded.push(b'\n');

        conn.writer.write_all(&encoded).await?;
        conn.writer.flush().await?;

        let mut line_buf = Vec::with_capacity(512);
        let n = read_bounded_line(&mut conn.reader, &mut line_buf, MAX_RPC_LINE_BYTES).await?;
        if n == 0 {
            return Err(ZydraError::Network(
                "zydrad closed the Unix socket connection unexpectedly".into(),
            ));
        }
        let line = std::str::from_utf8(&line_buf).map_err(|err| {
            ZydraError::Protocol(format!("invalid UTF-8 JSON-RPC response: {}", err))
        })?;

        let resp: JsonRpcResponse = serde_json::from_str(line.trim()).map_err(|err| {
            ZydraError::Protocol(format!("malformed JSON-RPC response: {}", err))
        })?;

        if resp.id != Value::from(id) {
            return Err(ZydraError::Protocol(format!(
                "JSON-RPC response id mismatch: expected {}, got {}",
                id, resp.id
            )));
        }

        if let Some(err) = resp.error {
            return Err(decode_rpc_error(&err));
        }

        Ok(resp.result.unwrap_or(Value::Null))
    }

    /// Execute a typed JSON-RPC 2.0 call against `zydrad`.
    pub async fn request<T: DeserializeOwned>(
        &self,
        method: &str,
        params: Value,
    ) -> ZydraResult<T> {
        let mut guard = self.conn.lock().await;
        self.ensure_connected_locked(&mut guard).await?;

        let raw = {
            let conn = guard.as_mut().expect("connection ensured");
            match self.send_on_connection(conn, method, params.clone()).await {
                Ok(val) => val,
                Err(ZydraError::Io(_)) | Err(ZydraError::Network(_)) => {
                    // Drop broken connection and retry once with fresh reconnect + handshake.
                    *guard = None;
                    self.ensure_connected_locked(&mut guard).await?;
                    let conn = guard.as_mut().expect("connection re-ensured");
                    self.send_on_connection(conn, method, params).await?
                }
                Err(other) => return Err(other),
            }
        };

        serde_json::from_value(raw).map_err(|err| {
            ZydraError::Protocol(format!(
                "failed to decode result for '{}': {}",
                method, err
            ))
        })
    }

    async fn request_unit(&self, method: &str, params: Value) -> ZydraResult<()> {
        let _: Value = self.request(method, params).await?;
        Ok(())
    }

    /// Request graceful shutdown of `zydrad`.
    pub async fn shutdown_daemon(&self) -> ZydraResult<()> {
        self.request_unit(methods::DAEMON_SHUTDOWN, json!({})).await
    }

    pub async fn start_recording(&self, instance: &str, output_path: &Path) -> ZydraResult<()> {
        self.request_unit(
            methods::MEDIA_START_RECORDING,
            json!({ "instance": instance, "output_path": output_path }),
        )
        .await
    }

    pub async fn stop_recording(&self, instance: &str) -> ZydraResult<PathBuf> {
        #[derive(serde::Deserialize)]
        struct Out {
            output_path: PathBuf,
        }
        let out: Out = self
            .request(methods::MEDIA_STOP_RECORDING, json!({ "instance": instance }))
            .await?;
        Ok(out.output_path)
    }

    pub async fn clipboard_get(&self) -> ZydraResult<String> {
        #[derive(serde::Deserialize)]
        struct Out {
            text: String,
        }
        let out: Out = self.request(methods::MEDIA_CLIPBOARD_GET, json!({})).await?;
        Ok(out.text)
    }

    pub async fn clipboard_set(&self, text: &str) -> ZydraResult<()> {
        self.request_unit(methods::MEDIA_CLIPBOARD_SET, json!({ "text": text }))
            .await
    }
}

/// Convert a wire `JsonRpcError` back into the corresponding structured `ZydraError` variant.
pub fn decode_rpc_error(err: &JsonRpcError) -> ZydraError {
    let tag = err.data.as_ref().map(|d| d.code.as_str());
    let msg = err.message.clone();

    match (tag, err.code) {
        (Some("usage"), _) | (None, -32602) => ZydraError::Usage(msg),
        (Some("not_found"), _) | (None, -32003) => ZydraError::NotFound(msg),
        (Some("busy"), _) | (None, -32004) => ZydraError::Busy(msg),
        (Some("boot_timeout"), _) | (None, -32005) => {
            let ms = extract_first_u64(&msg).unwrap_or(0);
            ZydraError::BootTimeout(ms)
        }
        (Some("sandbox"), _) | (None, -32006) => ZydraError::Sandbox(msg),
        (Some("runtime"), _) | (None, -32007) => ZydraError::Runtime(msg),
        (Some("format"), _) | (None, -32008) => ZydraError::Format(msg),
        (Some("resource_exhausted"), _) | (None, -32009) => ZydraError::ResourceExhausted(msg),
        (Some("network"), _) | (None, -32010) => ZydraError::Network(msg),
        (Some("protocol"), _) | (None, -32600 | -32601 | -32700) => ZydraError::Protocol(msg),
        (Some("io"), _) => ZydraError::Io(std::io::Error::other(msg)),
        _ => ZydraError::Internal(msg),
    }
}

fn extract_first_u64(s: &str) -> Option<u64> {
    let mut digits = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if !digits.is_empty() {
            break;
        }
    }
    digits.parse().ok()
}

async fn read_bounded_line<R: AsyncBufReadExt + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> ZydraResult<usize> {
    let mut total = 0usize;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(total);
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if total + take > max_bytes {
                return Err(ZydraError::Protocol(format!(
                    "RPC line exceeds limit of {} bytes",
                    max_bytes
                )));
            }
            buf.extend_from_slice(&available[..take]);
            reader.consume(take);
            total += take;
            return Ok(total);
        }
        let len = available.len();
        if total + len > max_bytes {
            return Err(ZydraError::Protocol(format!(
                "RPC line exceeds limit of {} bytes",
                max_bytes
            )));
        }
        buf.extend_from_slice(available);
        reader.consume(len);
        total += len;
    }
}

fn to_params<T: serde::Serialize>(val: T) -> ZydraResult<Value> {
    serde_json::to_value(val)
        .map_err(|err| ZydraError::Internal(format!("serialize RPC params: {}", err)))
}

#[async_trait]
impl InstanceController for ZydraClient {
    async fn daemon_status(&self) -> ZydraResult<DaemonStatus> {
        self.request(methods::DAEMON_STATUS, json!({})).await
    }

    async fn ram_budget(&self) -> ZydraResult<RamBudgetStatus> {
        self.request(methods::DAEMON_RAM_BUDGET, json!({})).await
    }

    async fn create_instance(&self, params: CreateInstanceParams) -> ZydraResult<InstanceProfile> {
        self.request(methods::INSTANCE_CREATE, to_params(params)?)
            .await
    }

    async fn list_instances(&self) -> ZydraResult<Vec<InstanceProfile>> {
        self.request(methods::INSTANCE_LIST, json!({})).await
    }

    async fn get_instance(&self, id_or_name: &str) -> ZydraResult<InstanceProfile> {
        self.request(methods::INSTANCE_GET, json!({ "instance": id_or_name }))
            .await
    }

    async fn delete_instance(&self, id_or_name: &str) -> ZydraResult<()> {
        self.request_unit(methods::INSTANCE_DELETE, json!({ "instance": id_or_name }))
            .await
    }

    async fn clone_instance(&self, params: CloneInstanceParams) -> ZydraResult<InstanceProfile> {
        self.request(methods::INSTANCE_CLONE, to_params(params)?)
            .await
    }

    async fn start_instance(&self, params: StartInstanceParams) -> ZydraResult<InstanceProfile> {
        self.request(methods::INSTANCE_START, to_params(params)?)
            .await
    }

    async fn stop_instance(&self, id_or_name: &str) -> ZydraResult<()> {
        self.request_unit(methods::INSTANCE_STOP, json!({ "instance": id_or_name }))
            .await
    }

    async fn instance_metrics(&self, id_or_name: &str) -> ZydraResult<InstanceMetrics> {
        self.request(
            methods::INSTANCE_METRICS,
            json!({ "instance": id_or_name }),
        )
        .await
    }

    async fn install_package(&self, params: InstallPackageParams) -> ZydraResult<InstalledPackage> {
        self.request(methods::PACKAGE_INSTALL, to_params(params)?)
            .await
    }

    async fn uninstall_package(&self, instance: &str, package: &str) -> ZydraResult<()> {
        self.request_unit(
            methods::PACKAGE_UNINSTALL,
            json!({ "instance": instance, "package": package }),
        )
        .await
    }

    async fn list_packages(&self, instance: &str) -> ZydraResult<Vec<InstalledPackage>> {
        self.request(methods::PACKAGE_LIST, json!({ "instance": instance }))
            .await
    }

    async fn launch_package(
        &self,
        instance: &str,
        package: &str,
        activity: Option<String>,
    ) -> ZydraResult<()> {
        self.request_unit(
            methods::PACKAGE_LAUNCH,
            json!({ "instance": instance, "package": package, "activity": activity }),
        )
        .await
    }

    async fn send_input(&self, instance: &str, event: InputEvent) -> ZydraResult<()> {
        self.request_unit(
            methods::INPUT_SEND,
            json!({ "instance": instance, "event": event }),
        )
        .await
    }

    async fn capture_screen(&self, instance: &str) -> ZydraResult<ScreenCaptureResult> {
        self.request(methods::SCREEN_CAPTURE, json!({ "instance": instance }))
            .await
    }

    async fn surface_info(&self, instance: &str) -> ZydraResult<SurfaceDescriptor> {
        self.request(
            methods::SCREEN_SURFACE_INFO,
            json!({ "instance": instance }),
        )
        .await
    }

    async fn dump_ui_tree(&self, instance: &str) -> ZydraResult<UiNode> {
        self.request(methods::UI_DUMP_TREE, json!({ "instance": instance }))
            .await
    }

    async fn create_snapshot(&self, instance: &str, name: &str) -> ZydraResult<SnapshotInfo> {
        self.request(
            methods::SNAPSHOT_CREATE,
            json!({ "instance": instance, "name": name }),
        )
        .await
    }

    async fn restore_snapshot(&self, instance: &str, snapshot_id: &str) -> ZydraResult<()> {
        self.request_unit(
            methods::SNAPSHOT_RESTORE,
            json!({ "instance": instance, "snapshot_id": snapshot_id }),
        )
        .await
    }

    async fn list_snapshots(&self, instance: &str) -> ZydraResult<Vec<SnapshotInfo>> {
        self.request(methods::SNAPSHOT_LIST, json!({ "instance": instance }))
            .await
    }

    async fn delete_snapshot(&self, instance: &str, snapshot_id: &str) -> ZydraResult<()> {
        self.request_unit(
            methods::SNAPSHOT_DELETE,
            json!({ "instance": instance, "snapshot_id": snapshot_id }),
        )
        .await
    }

    async fn acquire_lease(&self, params: LeaseAcquireParams) -> ZydraResult<LeaseInfo> {
        self.request(methods::LEASE_ACQUIRE, to_params(params)?)
            .await
    }

    async fn release_lease(&self, lease_id: &str) -> ZydraResult<()> {
        self.request_unit(methods::LEASE_RELEASE, json!({ "lease_id": lease_id }))
            .await
    }

    async fn list_leases(&self) -> ZydraResult<Vec<LeaseInfo>> {
        self.request(methods::LEASE_LIST, json!({})).await
    }

    async fn set_identity(&self, instance: &str, identity: DeviceIdentity) -> ZydraResult<()> {
        self.request_unit(
            methods::DEVICE_SET_IDENTITY,
            json!({ "instance": instance, "identity": identity }),
        )
        .await
    }

    async fn set_gps(&self, instance: &str, gps: GpsPoint) -> ZydraResult<()> {
        self.request_unit(
            methods::DEVICE_SET_GPS,
            json!({ "instance": instance, "gps": gps }),
        )
        .await
    }

    async fn set_sensors(&self, instance: &str, sensors: SensorState) -> ZydraResult<()> {
        self.request_unit(
            methods::DEVICE_SET_SENSORS,
            json!({ "instance": instance, "sensors": sensors }),
        )
        .await
    }

    async fn set_network(&self, instance: &str, network: NetworkProfile) -> ZydraResult<()> {
        self.request_unit(
            methods::DEVICE_SET_NETWORK,
            json!({ "instance": instance, "network": network }),
        )
        .await
    }

    async fn logcat(&self, instance: &str, limit: usize) -> ZydraResult<Vec<LogEntry>> {
        self.request(
            methods::DEBUG_LOGCAT,
            json!({ "instance": instance, "limit": limit }),
        )
        .await
    }

    async fn http_traffic(
        &self,
        instance: &str,
        limit: usize,
    ) -> ZydraResult<Vec<HttpTrafficEntry>> {
        self.request(
            methods::DEBUG_HTTP_TRAFFIC,
            json!({ "instance": instance, "limit": limit }),
        )
        .await
    }

    async fn add_hook(&self, instance: &str, hook: HookSpec) -> ZydraResult<()> {
        self.request_unit(
            methods::DEBUG_ADD_HOOK,
            json!({ "instance": instance, "hook": hook }),
        )
        .await
    }

    async fn remove_hook(&self, instance: &str, hook_id: &str) -> ZydraResult<()> {
        self.request_unit(
            methods::DEBUG_REMOVE_HOOK,
            json!({ "instance": instance, "hook_id": hook_id }),
        )
        .await
    }

    async fn list_hooks(&self, instance: &str) -> ZydraResult<Vec<HookSpec>> {
        self.request(methods::DEBUG_LIST_HOOKS, json!({ "instance": instance }))
            .await
    }

    async fn set_privileged(&self, instance: &str, enabled: bool) -> ZydraResult<()> {
        self.request_unit(
            methods::DEBUG_SET_PRIVILEGED,
            json!({ "instance": instance, "enabled": enabled }),
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use tokio::net::UnixListener;
    use zydra_proto::DEFAULT_API_PORT;
    use zydra_types::LaunchMode;

    static TEST_SOCK_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn unique_test_socket_path() -> PathBuf {
        let n = TEST_SOCK_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "zydra-client-test-{}-{}.sock",
            std::process::id(),
            n
        ))
    }

    async fn spawn_mock_daemon(sock_path: PathBuf) -> tokio::task::JoinHandle<()> {
        let _ = std::fs::remove_file(&sock_path);
        let listener = UnixListener::bind(&sock_path).unwrap();

        tokio::spawn(async move {
            let created_profile =
                InstanceProfile::new("mock-pixel", PathBuf::from("/tmp/zydra/mock-pixel"));
            while let Ok((stream, _)) = listener.accept().await {
                let profile = created_profile.clone();
                tokio::spawn(async move {
                    let (r, mut w) = stream.into_split();
                    let mut reader = BufReader::new(r);
                    let mut line = String::new();
                    while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                        let req: JsonRpcRequest = serde_json::from_str(line.trim()).unwrap();
                        let resp = match req.method.as_str() {
                            methods::HELLO => JsonRpcResponse::ok(
                                req.id,
                                serde_json::to_value(HelloResult {
                                    version: "0.1.0".into(),
                                    protocol: PROTOCOL_VERSION.into(),
                                    pid: 4242,
                                    api_port: DEFAULT_API_PORT,
                                    adb_server_port: Some(5037),
                                })
                                .unwrap(),
                            ),
                            methods::INSTANCE_CREATE => JsonRpcResponse::ok(
                                req.id,
                                serde_json::to_value(&profile).unwrap(),
                            ),
                            methods::INSTANCE_LIST => JsonRpcResponse::ok(
                                req.id,
                                serde_json::to_value(vec![profile.clone()]).unwrap(),
                            ),
                            methods::INSTANCE_GET => {
                                let name = req.params["instance"].as_str().unwrap_or_default();
                                if name == "missing" {
                                    JsonRpcResponse::err(
                                        req.id,
                                        JsonRpcError::from(&ZydraError::NotFound(
                                            "instance 'missing' not found".into(),
                                        )),
                                    )
                                } else if name == "locked" {
                                    JsonRpcResponse::err(
                                        req.id,
                                        JsonRpcError::from(&ZydraError::Busy(
                                            "instance locked".into(),
                                        )),
                                    )
                                } else {
                                    JsonRpcResponse::ok(
                                        req.id,
                                        serde_json::to_value(&profile).unwrap(),
                                    )
                                }
                            }
                            methods::INSTANCE_START => {
                                let force = req.params["force"].as_bool().unwrap_or(false);
                                if !force {
                                    JsonRpcResponse::err(
                                        req.id,
                                        JsonRpcError::from(&ZydraError::ResourceExhausted(
                                            "RAM budget exceeded".into(),
                                        )),
                                    )
                                } else {
                                    JsonRpcResponse::ok(
                                        req.id,
                                        serde_json::to_value(&profile).unwrap(),
                                    )
                                }
                            }
                            methods::SCREEN_CAPTURE => JsonRpcResponse::ok(
                                req.id,
                                serde_json::to_value(ScreenCaptureResult {
                                    width: 1080,
                                    height: 2400,
                                    png_base64: "iVBORw0KGgo=".into(),
                                })
                                .unwrap(),
                            ),
                            _ => JsonRpcResponse::ok(req.id, json!({ "ok": true })),
                        };

                        let out = format!("{}\n", serde_json::to_string(&resp).unwrap());
                        if w.write_all(out.as_bytes()).await.is_err() {
                            break;
                        }
                        line.clear();
                    }
                });
            }
        })
    }

    #[tokio::test]
    async fn client_handshake_typed_calls_and_error_decoding() {
        let sock = unique_test_socket_path();
        let server = spawn_mock_daemon(sock.clone()).await;

        let client = ZydraClient::connect_with_name(&sock, "unit-test")
            .await
            .unwrap();
        let hello = client.hello_info().await.unwrap();
        assert_eq!(hello.pid, 4242);
        assert_eq!(hello.protocol, PROTOCOL_VERSION);

        // Typed create & list
        let created = client
            .create_instance(CreateInstanceParams {
                name: "mock-pixel".into(),
                identity: None,
                network: None,
                limits: None,
            })
            .await
            .unwrap();
        assert_eq!(created.name, "mock-pixel");

        let all = client.list_instances().await.unwrap();
        assert_eq!(all.len(), 1);

        // Screen capture
        let shot = client.capture_screen("mock-pixel").await.unwrap();
        assert_eq!(shot.width, 1080);
        assert_eq!(shot.png_base64, "iVBORw0KGgo=");

        // Structured error decoding: NotFound, Busy, ResourceExhausted
        let err_nf = client.get_instance("missing").await.unwrap_err();
        assert!(matches!(err_nf, ZydraError::NotFound(_)));

        let err_busy = client.get_instance("locked").await.unwrap_err();
        assert!(matches!(err_busy, ZydraError::Busy(_)));

        let err_ram = client
            .start_instance(StartInstanceParams {
                instance: "mock-pixel".into(),
                launch_mode: LaunchMode::Headless { package: None },
                force: false,
            })
            .await
            .unwrap_err();
        assert!(matches!(err_ram, ZydraError::ResourceExhausted(_)));

        // Force override succeeds
        let started = client
            .start_instance(StartInstanceParams {
                instance: "mock-pixel".into(),
                launch_mode: LaunchMode::Headless { package: None },
                force: true,
            })
            .await
            .unwrap();
        assert_eq!(started.name, "mock-pixel");

        server.abort();
        let _ = std::fs::remove_file(&sock);
    }

    #[test]
    fn decode_all_structured_zydra_error_variants() {
        let cases = [
            ZydraError::Usage("bad arg".into()),
            ZydraError::NotFound("no inst".into()),
            ZydraError::Busy("locked".into()),
            ZydraError::BootTimeout(2500),
            ZydraError::ResourceExhausted("ram full".into()),
            ZydraError::Sandbox("denied".into()),
            ZydraError::Runtime("crash".into()),
            ZydraError::Format("bad dex".into()),
            ZydraError::Network("refused".into()),
            ZydraError::Protocol("bad frame".into()),
            ZydraError::Internal("oops".into()),
        ];

        for orig in &cases {
            let wire = JsonRpcError::from(orig);
            let decoded = decode_rpc_error(&wire);
            assert_eq!(decoded.error_code(), orig.error_code());
            assert_eq!(decoded.exit_code(), orig.exit_code());
            if let ZydraError::BootTimeout(ms) = orig {
                assert!(matches!(decoded, ZydraError::BootTimeout(v) if v == *ms));
            }
        }
    }
}
