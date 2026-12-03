//! Newline-delimited JSON-RPC 2.0 Unix Domain Socket server for `zydrad`.

use crate::ZydraDaemon;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tracing::{debug, info, warn};
use zydra_abi::InstanceController;
use zydra_proto::{
    methods, CloneInstanceParams, CreateInstanceParams, HelloParams, HelloResult,
    InstallPackageParams, JsonRpcError, JsonRpcRequest, JsonRpcResponse, LeaseAcquireParams,
    StartInstanceParams, MAX_RPC_LINE_BYTES, PROTOCOL_VERSION,
};
use zydra_types::{
    DeviceIdentity, GpsPoint, HookSpec, InputEvent, NetworkProfile, SensorState, ZydraError,
    ZydraResult,
};

#[derive(Deserialize)]
struct InstanceOnlyParam {
    instance: String,
}

#[derive(Deserialize)]
struct PackageUninstallParam {
    instance: String,
    package: String,
}

#[derive(Deserialize)]
struct PackageLaunchParam {
    instance: String,
    package: String,
    #[serde(default)]
    activity: Option<String>,
}

#[derive(Deserialize)]
struct InputSendParam {
    instance: String,
    event: InputEvent,
}

#[derive(Deserialize)]
struct SnapshotCreateParam {
    instance: String,
    name: String,
}

#[derive(Deserialize)]
struct SnapshotIdParam {
    instance: String,
    snapshot_id: String,
}

#[derive(Deserialize)]
struct LeaseReleaseParam {
    lease_id: String,
}

#[derive(Deserialize)]
struct SetIdentityParam {
    instance: String,
    identity: DeviceIdentity,
}

#[derive(Deserialize)]
struct SetGpsParam {
    instance: String,
    gps: GpsPoint,
}

#[derive(Deserialize)]
struct SetSensorsParam {
    instance: String,
    sensors: SensorState,
}

#[derive(Deserialize)]
struct SetNetworkParam {
    instance: String,
    network: NetworkProfile,
}

#[derive(Deserialize)]
struct LimitParam {
    instance: String,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    200
}

#[derive(Deserialize)]
struct AddHookParam {
    instance: String,
    hook: HookSpec,
}

#[derive(Deserialize)]
struct RemoveHookParam {
    instance: String,
    hook_id: String,
}

#[derive(Deserialize)]
struct SetPrivilegedParam {
    instance: String,
    enabled: bool,
}

#[derive(Deserialize)]
struct StartRecordingParam {
    instance: String,
    output_path: PathBuf,
}

#[derive(Deserialize)]
struct ClipboardSetParam {
    text: String,
}

fn parse_params<T: for<'de> Deserialize<'de>>(params: Value) -> ZydraResult<T> {
    serde_json::from_value(params)
        .map_err(|err| ZydraError::Usage(format!("invalid RPC params: {}", err)))
}

fn to_value<T: serde::Serialize>(val: T) -> ZydraResult<Value> {
    serde_json::to_value(val)
        .map_err(|err| ZydraError::Internal(format!("failed to serialize RPC result: {}", err)))
}

/// Dispatch a single JSON-RPC 2.0 request against `ZydraDaemon`.
pub async fn dispatch_rpc(
    daemon: &Arc<ZydraDaemon>,
    req: JsonRpcRequest,
    shutdown_tx: Option<&watch::Sender<bool>>,
) -> JsonRpcResponse {
    if req.jsonrpc != "2.0" {
        return JsonRpcResponse::err(
            req.id,
            JsonRpcError::from(&ZydraError::Protocol(format!(
                "unsupported jsonrpc version '{}'",
                req.jsonrpc
            ))),
        );
    }

    let id = req.id.clone();
    let result: ZydraResult<Value> = match req.method.as_str() {
        methods::HELLO => {
            let parsed: ZydraResult<HelloParams> = parse_params(req.params);
            parsed.and_then(|p| {
                debug!(client = %p.client, version = %p.version, "JSON-RPC hello handshake");
                let res = HelloResult {
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    protocol: PROTOCOL_VERSION.to_string(),
                    pid: std::process::id(),
                    api_port: daemon.api_port(),
                    adb_server_port: daemon.adb_server_port(),
                };
                to_value(res)
            })
        }
        methods::DAEMON_STATUS => daemon.daemon_status().await.and_then(to_value),
        methods::DAEMON_SHUTDOWN => {
            if let Some(tx) = shutdown_tx {
                let _ = tx.send(true);
            }
            Ok(json!({ "ok": true }))
        }
        methods::DAEMON_RAM_BUDGET => daemon.ram_budget().await.and_then(to_value),

        methods::INSTANCE_CREATE => match parse_params::<CreateInstanceParams>(req.params) {
            Ok(p) => daemon.create_instance(p).await.and_then(to_value),
            Err(e) => Err(e),
        },
        methods::INSTANCE_LIST => daemon.list_instances().await.and_then(to_value),
        methods::INSTANCE_GET => match parse_params::<InstanceOnlyParam>(req.params) {
            Ok(p) => daemon.get_instance(&p.instance).await.and_then(to_value),
            Err(e) => Err(e),
        },
        methods::INSTANCE_DELETE => match parse_params::<InstanceOnlyParam>(req.params) {
            Ok(p) => daemon
                .delete_instance(&p.instance)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },
        methods::INSTANCE_CLONE => match parse_params::<CloneInstanceParams>(req.params) {
            Ok(p) => daemon.clone_instance(p).await.and_then(to_value),
            Err(e) => Err(e),
        },
        methods::INSTANCE_START => match parse_params::<StartInstanceParams>(req.params) {
            Ok(p) => daemon.start_instance(p).await.and_then(to_value),
            Err(e) => Err(e),
        },
        methods::INSTANCE_STOP => match parse_params::<InstanceOnlyParam>(req.params) {
            Ok(p) => daemon
                .stop_instance(&p.instance)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },
        methods::INSTANCE_METRICS => match parse_params::<InstanceOnlyParam>(req.params) {
            Ok(p) => daemon.instance_metrics(&p.instance).await.and_then(to_value),
            Err(e) => Err(e),
        },

        methods::PACKAGE_INSTALL => match parse_params::<InstallPackageParams>(req.params) {
            Ok(p) => daemon.install_package(p).await.and_then(to_value),
            Err(e) => Err(e),
        },
        methods::PACKAGE_UNINSTALL => match parse_params::<PackageUninstallParam>(req.params) {
            Ok(p) => daemon
                .uninstall_package(&p.instance, &p.package)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },
        methods::PACKAGE_LIST => match parse_params::<InstanceOnlyParam>(req.params) {
            Ok(p) => daemon.list_packages(&p.instance).await.and_then(to_value),
            Err(e) => Err(e),
        },
        methods::PACKAGE_LAUNCH => match parse_params::<PackageLaunchParam>(req.params) {
            Ok(p) => daemon
                .launch_package(&p.instance, &p.package, p.activity)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },

        methods::INPUT_SEND => match parse_params::<InputSendParam>(req.params) {
            Ok(p) => daemon
                .send_input(&p.instance, p.event)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },
        methods::SCREEN_CAPTURE => match parse_params::<InstanceOnlyParam>(req.params) {
            Ok(p) => daemon.capture_screen(&p.instance).await.and_then(to_value),
            Err(e) => Err(e),
        },
        methods::SCREEN_SURFACE_INFO => match parse_params::<InstanceOnlyParam>(req.params) {
            Ok(p) => daemon.surface_info(&p.instance).await.and_then(to_value),
            Err(e) => Err(e),
        },
        methods::UI_DUMP_TREE => match parse_params::<InstanceOnlyParam>(req.params) {
            Ok(p) => daemon.dump_ui_tree(&p.instance).await.and_then(to_value),
            Err(e) => Err(e),
        },

        methods::SNAPSHOT_CREATE => match parse_params::<SnapshotCreateParam>(req.params) {
            Ok(p) => daemon
                .create_snapshot(&p.instance, &p.name)
                .await
                .and_then(to_value),
            Err(e) => Err(e),
        },
        methods::SNAPSHOT_RESTORE => match parse_params::<SnapshotIdParam>(req.params) {
            Ok(p) => daemon
                .restore_snapshot(&p.instance, &p.snapshot_id)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },
        methods::SNAPSHOT_LIST => match parse_params::<InstanceOnlyParam>(req.params) {
            Ok(p) => daemon.list_snapshots(&p.instance).await.and_then(to_value),
            Err(e) => Err(e),
        },
        methods::SNAPSHOT_DELETE => match parse_params::<SnapshotIdParam>(req.params) {
            Ok(p) => daemon
                .delete_snapshot(&p.instance, &p.snapshot_id)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },

        methods::LEASE_ACQUIRE => match parse_params::<LeaseAcquireParams>(req.params) {
            Ok(p) => daemon.acquire_lease(p).await.and_then(to_value),
            Err(e) => Err(e),
        },
        methods::LEASE_RELEASE => match parse_params::<LeaseReleaseParam>(req.params) {
            Ok(p) => daemon
                .release_lease(&p.lease_id)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },
        methods::LEASE_LIST => daemon.list_leases().await.and_then(to_value),

        methods::DEVICE_SET_IDENTITY => match parse_params::<SetIdentityParam>(req.params) {
            Ok(p) => daemon
                .set_identity(&p.instance, p.identity)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },
        methods::DEVICE_SET_GPS => match parse_params::<SetGpsParam>(req.params) {
            Ok(p) => daemon
                .set_gps(&p.instance, p.gps)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },
        methods::DEVICE_SET_SENSORS => match parse_params::<SetSensorsParam>(req.params) {
            Ok(p) => daemon
                .set_sensors(&p.instance, p.sensors)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },
        methods::DEVICE_SET_NETWORK => match parse_params::<SetNetworkParam>(req.params) {
            Ok(p) => daemon
                .set_network(&p.instance, p.network)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },

        methods::DEBUG_LOGCAT => match parse_params::<LimitParam>(req.params) {
            Ok(p) => daemon.logcat(&p.instance, p.limit).await.and_then(to_value),
            Err(e) => Err(e),
        },
        methods::DEBUG_HTTP_TRAFFIC => match parse_params::<LimitParam>(req.params) {
            Ok(p) => daemon
                .http_traffic(&p.instance, p.limit)
                .await
                .and_then(to_value),
            Err(e) => Err(e),
        },
        methods::DEBUG_ADD_HOOK => match parse_params::<AddHookParam>(req.params) {
            Ok(p) => daemon
                .add_hook(&p.instance, p.hook)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },
        methods::DEBUG_REMOVE_HOOK => match parse_params::<RemoveHookParam>(req.params) {
            Ok(p) => daemon
                .remove_hook(&p.instance, &p.hook_id)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },
        methods::DEBUG_LIST_HOOKS => match parse_params::<InstanceOnlyParam>(req.params) {
            Ok(p) => daemon.list_hooks(&p.instance).await.and_then(to_value),
            Err(e) => Err(e),
        },
        methods::DEBUG_SET_PRIVILEGED => match parse_params::<SetPrivilegedParam>(req.params) {
            Ok(p) => daemon
                .set_privileged(&p.instance, p.enabled)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },

        methods::MEDIA_START_RECORDING => match parse_params::<StartRecordingParam>(req.params) {
            Ok(p) => daemon
                .start_recording(&p.instance, &p.output_path)
                .await
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },
        methods::MEDIA_STOP_RECORDING => match parse_params::<InstanceOnlyParam>(req.params) {
            Ok(p) => daemon
                .stop_recording(&p.instance)
                .await
                .map(|path| json!({ "output_path": path })),
            Err(e) => Err(e),
        },
        methods::MEDIA_CLIPBOARD_GET => daemon
            .clipboard_get()
            .map(|text| json!({ "text": text })),
        methods::MEDIA_CLIPBOARD_SET => match parse_params::<ClipboardSetParam>(req.params) {
            Ok(p) => daemon
                .clipboard_set(&p.text)
                .map(|()| json!({ "ok": true })),
            Err(e) => Err(e),
        },

        unknown => {
            return JsonRpcResponse::err(
                id,
                JsonRpcError {
                    code: -32601,
                    message: format!("method not found: {}", unknown),
                    data: None,
                },
            );
        }
    };

    match result {
        Ok(val) => JsonRpcResponse::ok(id, val),
        Err(err) => JsonRpcResponse::err(id, JsonRpcError::from(&err)),
    }
}

/// Run the newline-delimited JSON-RPC 2.0 Unix domain socket server until shutdown is signaled.
pub async fn run_unix_socket_server(
    daemon: Arc<ZydraDaemon>,
    socket_path: impl AsRef<Path>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> ZydraResult<()> {
    let socket_path = socket_path.as_ref().to_path_buf();
    if let Some(parent) = socket_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if socket_path.exists() {
        let _ = std::fs::remove_file(&socket_path);
    }

    let listener = UnixListener::bind(&socket_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600));
    }

    info!(socket = %socket_path.display(), "zydrad Unix JSON-RPC server listening");

    let (internal_shutdown_tx, mut internal_shutdown_rx) = watch::channel(false);

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = internal_shutdown_rx.changed() => {
                if *internal_shutdown_rx.borrow() {
                    break;
                }
            }
            accept_res = listener.accept() => {
                match accept_res {
                    Ok((stream, _addr)) => {
                        let daemon = Arc::clone(&daemon);
                        let shutdown_tx = internal_shutdown_tx.clone();
                        tokio::spawn(async move {
                            if let Err(err) = handle_connection(daemon, stream, shutdown_tx).await {
                                warn!(error = %err, "Unix RPC client session ended with error");
                            }
                        });
                    }
                    Err(err) => {
                        warn!(error = %err, "Unix listener accept error");
                    }
                }
            }
        }
    }

    let _ = std::fs::remove_file(&socket_path);
    Ok(())
}

/// Convenience helper using the daemon's configured `socket_path`.
pub async fn serve_unix_socket(
    daemon: Arc<ZydraDaemon>,
    shutdown_rx: watch::Receiver<bool>,
) -> ZydraResult<()> {
    let path = daemon.socket_path().to_path_buf();
    run_unix_socket_server(daemon, path, shutdown_rx).await
}

async fn handle_connection(
    daemon: Arc<ZydraDaemon>,
    stream: UnixStream,
    shutdown_tx: watch::Sender<bool>,
) -> ZydraResult<()> {
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::with_capacity(1024);

    loop {
        buf.clear();
        let n = read_bounded_line(&mut reader, &mut buf, MAX_RPC_LINE_BYTES).await?;
        if n == 0 {
            break;
        }
        let line = std::str::from_utf8(&buf)
            .map_err(|err| ZydraError::Protocol(format!("invalid UTF-8 RPC line: {}", err)))?
            .trim();
        if line.is_empty() {
            continue;
        }

        let response = match serde_json::from_str::<JsonRpcRequest>(line) {
            Ok(req) => dispatch_rpc(&daemon, req, Some(&shutdown_tx)).await,
            Err(err) => JsonRpcResponse::err(
                Value::Null,
                JsonRpcError {
                    code: -32700,
                    message: format!("parse error: {}", err),
                    data: None,
                },
            ),
        };

        let mut encoded = serde_json::to_vec(&response)
            .map_err(|err| ZydraError::Internal(format!("serialize RPC response: {}", err)))?;
        encoded.push(b'\n');
        writer.write_all(&encoded).await?;
        writer.flush().await?;
    }

    Ok(())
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
