//! Wire protocol schemas shared across zydrad, CLI, MCP, REST/WS API, ADB bridge, GPUI, and workers.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use zydra_types::{
    DeviceIdentity, GpsPoint, HookSpec, HttpTrafficEntry, InputEvent, InstanceId, InstanceMetrics,
    InstanceProfile, LaunchMode, LeaseInfo, LogEntry, NetworkProfile, RamBudgetStatus,
    ResourceLimits, SensorState, SnapshotInfo, UiNode, ZydraError,
};

pub const PROTOCOL_VERSION: &str = "0.1";
pub const DEFAULT_API_PORT: u16 = 7777;
pub const DEFAULT_ADB_SERVER_PORT: u16 = 5037;
pub const DEFAULT_ADB_BASE_PORT: u16 = 5555;
pub const DEFAULT_JDWP_BASE_PORT: u16 = 8700;
pub const MAX_RPC_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Default Unix domain socket path for `zydrad` (`~/.zydra/daemon.sock` or `$ZYDRA_HOME/daemon.sock`).
pub fn default_home_dir() -> PathBuf {
    if let Ok(home) = std::env::var("ZYDRA_HOME") {
        return PathBuf::from(home);
    }
    if let Ok(user_home) = std::env::var("HOME") {
        return PathBuf::from(user_home).join(".zydra");
    }
    PathBuf::from("/tmp/.zydra")
}

pub fn default_socket_path() -> PathBuf {
    default_home_dir().join("daemon.sock")
}

/// JSON-RPC 2.0 request (newline-delimited over Unix domain socket).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub id: Value,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

impl JsonRpcRequest {
    pub fn new(id: impl Into<Value>, method: impl Into<String>, params: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id: id.into(),
            method: method.into(),
            params,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcErrorData {
    pub code: String,
    pub exit_code: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<JsonRpcErrorData>,
}

impl From<&ZydraError> for JsonRpcError {
    fn from(err: &ZydraError) -> Self {
        Self {
            code: err.jsonrpc_code(),
            message: err.to_string(),
            data: Some(JsonRpcErrorData {
                code: err.error_code().to_string(),
                exit_code: err.exit_code(),
                details: None,
            }),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Value, error: JsonRpcError) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(error),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcNotification {
    pub jsonrpc: String,
    pub method: String,
    pub params: Value,
}

/// Canonical RPC method names handled by `zydrad`.
pub mod methods {
    pub const HELLO: &str = "hello";
    pub const DAEMON_STATUS: &str = "daemon.status";
    pub const DAEMON_SHUTDOWN: &str = "daemon.shutdown";
    pub const DAEMON_RAM_BUDGET: &str = "daemon.ram_budget";

    pub const INSTANCE_CREATE: &str = "instance.create";
    pub const INSTANCE_LIST: &str = "instance.list";
    pub const INSTANCE_GET: &str = "instance.get";
    pub const INSTANCE_DELETE: &str = "instance.delete";
    pub const INSTANCE_CLONE: &str = "instance.clone";
    pub const INSTANCE_START: &str = "instance.start";
    pub const INSTANCE_STOP: &str = "instance.stop";
    pub const INSTANCE_METRICS: &str = "instance.metrics";

    pub const PACKAGE_INSTALL: &str = "package.install";
    pub const PACKAGE_UNINSTALL: &str = "package.uninstall";
    pub const PACKAGE_LIST: &str = "package.list";
    pub const PACKAGE_LAUNCH: &str = "package.launch";

    pub const INPUT_SEND: &str = "input.send";
    pub const SCREEN_CAPTURE: &str = "screen.capture";
    pub const SCREEN_SURFACE_INFO: &str = "screen.surface_info";
    pub const UI_DUMP_TREE: &str = "ui.dump_tree";

    pub const SNAPSHOT_CREATE: &str = "snapshot.create";
    pub const SNAPSHOT_RESTORE: &str = "snapshot.restore";
    pub const SNAPSHOT_LIST: &str = "snapshot.list";
    pub const SNAPSHOT_DELETE: &str = "snapshot.delete";

    pub const LEASE_ACQUIRE: &str = "lease.acquire";
    pub const LEASE_RELEASE: &str = "lease.release";
    pub const LEASE_LIST: &str = "lease.list";

    pub const DEVICE_SET_IDENTITY: &str = "device.set_identity";
    pub const DEVICE_SET_GPS: &str = "device.set_gps";
    pub const DEVICE_SET_SENSORS: &str = "device.set_sensors";
    pub const DEVICE_SET_NETWORK: &str = "device.set_network";

    pub const DEBUG_LOGCAT: &str = "debug.logcat";
    pub const DEBUG_HTTP_TRAFFIC: &str = "debug.http_traffic";
    pub const DEBUG_ADD_HOOK: &str = "debug.add_hook";
    pub const DEBUG_REMOVE_HOOK: &str = "debug.remove_hook";
    pub const DEBUG_LIST_HOOKS: &str = "debug.list_hooks";
    pub const DEBUG_SET_PRIVILEGED: &str = "debug.set_privileged";

    pub const MEDIA_START_RECORDING: &str = "media.start_recording";
    pub const MEDIA_STOP_RECORDING: &str = "media.stop_recording";
    pub const MEDIA_CLIPBOARD_GET: &str = "media.clipboard_get";
    pub const MEDIA_CLIPBOARD_SET: &str = "media.clipboard_set";
}

/// Zero-copy macOS `IOSurface` (or shared-memory fallback) framebuffer descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceDescriptor {
    pub instance_id: InstanceId,
    pub io_surface_id: Option<u32>,
    pub shm_path: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub stride_bytes: u32,
    pub generation: u64,
    pub headless: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelloParams {
    pub version: String,
    pub client: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelloResult {
    pub version: String,
    pub protocol: String,
    pub pid: u32,
    pub api_port: u16,
    pub adb_server_port: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateInstanceParams {
    pub name: String,
    #[serde(default)]
    pub identity: Option<DeviceIdentity>,
    #[serde(default)]
    pub network: Option<NetworkProfile>,
    #[serde(default)]
    pub limits: Option<ResourceLimits>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartInstanceParams {
    pub instance: String,
    #[serde(default)]
    pub launch_mode: LaunchMode,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloneInstanceParams {
    pub source: String,
    pub new_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallPackageParams {
    pub instance: String,
    pub apk_path: PathBuf,
    #[serde(default)]
    pub grant_permissions: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaseAcquireParams {
    pub holder: String,
    pub source_instance: Option<String>,
    pub ttl_seconds: Option<u64>,
    #[serde(default = "default_true")]
    pub headless: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenCaptureResult {
    pub width: u32,
    pub height: u32,
    pub png_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub version: String,
    pub pid: u32,
    pub uptime_secs: u64,
    pub socket_path: PathBuf,
    pub api_bind: String,
    pub adb_server_port: Option<u16>,
    pub ram_budget: RamBudgetStatus,
    pub total_instances: usize,
    pub active_leases: usize,
}

/// Commands sent from `zydrad` to a sandboxed `zydra-worker` child process.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum WorkerCommand {
    Launch {
        mode: LaunchMode,
    },
    InstallApk {
        apk_path: PathBuf,
    },
    SendInput {
        event: InputEvent,
    },
    CapturePng,
    DumpUiTree,
    SetHeadless {
        headless: bool,
    },
    UpdateGps {
        gps: GpsPoint,
    },
    UpdateSensors {
        sensors: SensorState,
    },
    UpdateNetwork {
        network: NetworkProfile,
    },
    AddHook {
        hook: HookSpec,
    },
    RemoveHook {
        hook_id: String,
    },
    SetPrivileged {
        enabled: bool,
    },
    GetMetrics,
    Shutdown,
}

/// Events emitted from a sandboxed `zydra-worker` back to `zydrad`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum WorkerEvent {
    Ready {
        boot_ms: u64,
        surface: SurfaceDescriptor,
        jdwp_port: Option<u16>,
    },
    FrameReady {
        surface: SurfaceDescriptor,
    },
    PngCaptured {
        width: u32,
        height: u32,
        png_base64: String,
    },
    UiTree {
        root: UiNode,
    },
    Metrics {
        metrics: InstanceMetrics,
    },
    Log {
        entry: LogEntry,
    },
    HttpTraffic {
        entry: HttpTrafficEntry,
    },
    Error {
        message: String,
    },
    Exited {
        code: i32,
    },
}

/// WebSocket messages exchanged with `zydra-api` clients (GPUI / web / automation).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsClientMsg {
    Subscribe {
        instance_id: InstanceId,
        frames: bool,
        logcat: bool,
        http: bool,
    },
    Input {
        instance_id: InstanceId,
        event: InputEvent,
    },
    Ping,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsServerMsg {
    Snapshot {
        instances: Vec<InstanceProfile>,
        ram_budget: RamBudgetStatus,
    },
    Frame {
        instance_id: InstanceId,
        width: u32,
        height: u32,
        png_base64: String,
    },
    Log {
        instance_id: InstanceId,
        entry: LogEntry,
    },
    Http {
        instance_id: InstanceId,
        entry: HttpTrafficEntry,
    },
    Metrics {
        instance_id: InstanceId,
        metrics: InstanceMetrics,
    },
    LeaseUpdated {
        lease: LeaseInfo,
    },
    SnapshotUpdated {
        snapshot: SnapshotInfo,
    },
    Pong,
}
