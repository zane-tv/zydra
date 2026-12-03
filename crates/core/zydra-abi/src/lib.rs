//! Frozen internal Rust traits connecting all 8 Zydra parallel engineering lanes.
//!
//! Because every subsystem depends only on these traits + `zydra-types` + `zydra-proto`,
//! all 8 lanes can build, mock, and unit-test completely independently in parallel.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use zydra_proto::{
    CloneInstanceParams, CreateInstanceParams, DaemonStatus, InstallPackageParams,
    LeaseAcquireParams, ScreenCaptureResult, StartInstanceParams, SurfaceDescriptor,
};
use zydra_types::{
    ColorRgba, DeviceIdentity, GpsPoint, HookSpec, HttpTrafficEntry, InputEvent, InstalledPackage,
    InstanceMetrics, InstanceProfile, LeaseInfo, LogEntry, NetworkProfile, Point, RamBudgetStatus,
    Rect, ResourceLimits, SensorState, SnapshotInfo, UiNode, ZydraResult,
};

/// Dynamic value passed across the Rust DEX VM, JIT, JNI, and Framework boundaries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DexValue {
    Void,
    Bool(bool),
    Byte(i8),
    Short(i16),
    Char(u16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ObjectRef(u32),
    String(String),
    Null,
}

impl DexValue {
    pub fn as_i32(&self) -> Option<i32> {
        match *self {
            Self::Int(v) => Some(v),
            Self::Bool(b) => Some(i32::from(b)),
            Self::Byte(v) => Some(i32::from(v)),
            Self::Short(v) => Some(i32::from(v)),
            Self::Char(v) => Some(i32::from(v)),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

/// Callback signature for Rust-implemented JNI / framework native methods.
pub type NativeMethodFn = Box<dyn Fn(&[DexValue]) -> ZydraResult<DexValue> + Send + Sync>;

/// Lane B contract: Clean-room Rust DEX execution engine (Interpreter + Cranelift JIT/AOT + GC + JDWP + Hooks).
pub trait DexEngine: Send + Sync {
    fn load_dex_bytes(&mut self, name: &str, bytes: &[u8]) -> ZydraResult<usize>;
    fn invoke_method(
        &mut self,
        class_descriptor: &str,
        method_name: &str,
        proto_descriptor: &str,
        args: &[DexValue],
    ) -> ZydraResult<DexValue>;
    fn register_native(
        &mut self,
        class_descriptor: &str,
        method_name: &str,
        proto_descriptor: &str,
        handler: NativeMethodFn,
    );
    fn install_hook(&mut self, hook: HookSpec) -> ZydraResult<()>;
    fn remove_hook(&mut self, hook_id: &str) -> ZydraResult<()>;
    fn list_hooks(&self) -> Vec<HookSpec>;
    fn heap_usage_bytes(&self) -> usize;
    fn heap_limit_bytes(&self) -> usize;
    fn gc_collect(&mut self) -> usize;
    fn jdwp_port(&self) -> Option<u16>;
}

/// Lane C contract: ARM64 ELF shared object loader & Bionic symbol resolver.
pub trait ElfLoader: Send + Sync {
    fn load_library(&mut self, soname: &str, elf_bytes: &[u8]) -> ZydraResult<u64>;
    fn resolve_symbol(&self, soname: Option<&str>, symbol: &str) -> Option<usize>;
    fn loaded_libraries(&self) -> Vec<String>;
    fn supports_x18_abi_toggle(&self) -> bool;
}

/// Lane F contract: Jailed Android Virtual RootFS + APFS CoW snapshots/clones.
pub trait VirtualFs: Send + Sync {
    /// Resolve an Android path (e.g. `/data/data/com.foo/files/a.txt`) safely inside the instance jail.
    fn resolve_android_path(&self, android_path: &str) -> ZydraResult<PathBuf>;
    fn read_file(&self, android_path: &str) -> ZydraResult<Vec<u8>>;
    fn write_file(&self, android_path: &str, data: &[u8]) -> ZydraResult<()>;
    fn list_dir(&self, android_path: &str) -> ZydraResult<Vec<String>>;
    fn mkdir_all(&self, android_path: &str) -> ZydraResult<()>;
    fn remove(&self, android_path: &str) -> ZydraResult<()>;
    fn root_host_dir(&self) -> &Path;
    fn snapshot_cow(&self, snapshot_name: &str) -> ZydraResult<SnapshotInfo>;
    fn restore_cow(&self, snapshot_id: &str) -> ZydraResult<()>;
    fn clone_rootfs_to(&self, dest_dir: &Path) -> ZydraResult<bool>;
}

/// Lane F contract: macOS Seatbelt SBPL sandboxing + per-process rlimit enforcement.
pub trait SandboxEnforcer: Send + Sync {
    fn generate_sbpl_profile(&self, rootfs_dir: &Path, allow_network: bool) -> String;
    fn apply_current_process(&self, rootfs_dir: &Path, allow_network: bool) -> ZydraResult<()>;
    fn enforce_rlimits(&self, limits: &ResourceLimits) -> ZydraResult<()>;
}

/// Lane F contract: Per-instance network routing, proxy, MITM TLS, and traffic inspection.
pub trait NetworkRouter: Send + Sync {
    fn profile(&self) -> NetworkProfile;
    fn update_profile(&self, profile: NetworkProfile) -> ZydraResult<()>;
    fn is_offline(&self) -> bool;
    fn ssl_pinning_bypass_enabled(&self) -> bool;
    fn mitm_ca_cert_pem(&self) -> ZydraResult<String>;
    fn record_traffic(&self, entry: HttpTrafficEntry);
    fn recent_traffic(&self, limit: usize) -> Vec<HttpTrafficEntry>;
}

/// Declarative 2D Canvas drawing command emitted by `zydra-fw-ui` and executed by `zydra-render-2d`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DrawCommand {
    Clear {
        color: ColorRgba,
    },
    FillRect {
        rect: Rect,
        color: ColorRgba,
    },
    StrokeRect {
        rect: Rect,
        color: ColorRgba,
        stroke_width: f32,
    },
    RoundRect {
        rect: Rect,
        radius: f32,
        fill: Option<ColorRgba>,
        stroke: Option<(ColorRgba, f32)>,
    },
    Circle {
        center: Point,
        radius: f32,
        color: ColorRgba,
    },
    Line {
        from: Point,
        to: Point,
        color: ColorRgba,
        stroke_width: f32,
    },
    Text {
        text: String,
        x: f32,
        y: f32,
        font_size: f32,
        color: ColorRgba,
        bold: bool,
    },
    /// Draw a straight RGBA8 bitmap scaled into `rect` with optional rounded-corner clipping.
    Image {
        rect: Rect,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        corner_radius: f32,
    },
    ClipRect {
        rect: Rect,
    },
    Save,
    Restore,
    Translate {
        dx: f32,
        dy: f32,
    },
    Scale {
        sx: f32,
        sy: f32,
    },
}

/// Lane E contract: Pure-Rust 2D/GPU Canvas Renderer producing `IOSurface` + PNG captures.
pub trait RenderBackend: Send + Sync {
    fn resize(&mut self, width: u32, height: u32) -> ZydraResult<()>;
    fn set_headless(&mut self, headless: bool);
    fn is_headless(&self) -> bool;
    fn submit_commands(&mut self, commands: &[DrawCommand]) -> ZydraResult<SurfaceDescriptor>;
    fn capture_png(&mut self) -> ZydraResult<Vec<u8>>;
    fn surface_descriptor(&self) -> SurfaceDescriptor;
}

/// Lane E contract: Media capture, virtual camera, and 2-way clipboard bridge.
pub trait MediaController: Send + Sync {
    fn encode_rgba_to_png(&self, width: u32, height: u32, rgba: &[u8]) -> ZydraResult<Vec<u8>>;
    fn start_recording(&self, instance: &str, output_path: &Path) -> ZydraResult<()>;
    fn stop_recording(&self, instance: &str) -> ZydraResult<PathBuf>;
    fn clipboard_get(&self) -> ZydraResult<String>;
    fn clipboard_set(&self, text: &str) -> ZydraResult<()>;
}

/// Unified async control-plane trait implemented by `zydra-daemon` and `zydra-client`,
/// consumed by `zydra-api`, `zydra-mcp`, `zydra-adb`, `zydra-cli`, and `zydra-ui-*`.
#[async_trait]
pub trait InstanceController: Send + Sync {
    async fn daemon_status(&self) -> ZydraResult<DaemonStatus>;
    async fn ram_budget(&self) -> ZydraResult<RamBudgetStatus>;

    async fn create_instance(&self, params: CreateInstanceParams) -> ZydraResult<InstanceProfile>;
    async fn list_instances(&self) -> ZydraResult<Vec<InstanceProfile>>;
    async fn get_instance(&self, id_or_name: &str) -> ZydraResult<InstanceProfile>;
    async fn delete_instance(&self, id_or_name: &str) -> ZydraResult<()>;
    async fn clone_instance(&self, params: CloneInstanceParams) -> ZydraResult<InstanceProfile>;
    async fn start_instance(&self, params: StartInstanceParams) -> ZydraResult<InstanceProfile>;
    async fn stop_instance(&self, id_or_name: &str) -> ZydraResult<()>;
    async fn instance_metrics(&self, id_or_name: &str) -> ZydraResult<InstanceMetrics>;

    async fn install_package(&self, params: InstallPackageParams) -> ZydraResult<InstalledPackage>;
    async fn uninstall_package(&self, instance: &str, package: &str) -> ZydraResult<()>;
    async fn list_packages(&self, instance: &str) -> ZydraResult<Vec<InstalledPackage>>;
    async fn launch_package(
        &self,
        instance: &str,
        package: &str,
        activity: Option<String>,
    ) -> ZydraResult<()>;

    async fn send_input(&self, instance: &str, event: InputEvent) -> ZydraResult<()>;
    async fn capture_screen(&self, instance: &str) -> ZydraResult<ScreenCaptureResult>;
    async fn surface_info(&self, instance: &str) -> ZydraResult<SurfaceDescriptor>;
    async fn dump_ui_tree(&self, instance: &str) -> ZydraResult<UiNode>;

    async fn create_snapshot(&self, instance: &str, name: &str) -> ZydraResult<SnapshotInfo>;
    async fn restore_snapshot(&self, instance: &str, snapshot_id: &str) -> ZydraResult<()>;
    async fn list_snapshots(&self, instance: &str) -> ZydraResult<Vec<SnapshotInfo>>;
    async fn delete_snapshot(&self, instance: &str, snapshot_id: &str) -> ZydraResult<()>;

    async fn acquire_lease(&self, params: LeaseAcquireParams) -> ZydraResult<LeaseInfo>;
    async fn release_lease(&self, lease_id: &str) -> ZydraResult<()>;
    async fn list_leases(&self) -> ZydraResult<Vec<LeaseInfo>>;

    async fn set_identity(&self, instance: &str, identity: DeviceIdentity) -> ZydraResult<()>;
    async fn set_gps(&self, instance: &str, gps: GpsPoint) -> ZydraResult<()>;
    async fn set_sensors(&self, instance: &str, sensors: SensorState) -> ZydraResult<()>;
    async fn set_network(&self, instance: &str, network: NetworkProfile) -> ZydraResult<()>;

    async fn logcat(&self, instance: &str, limit: usize) -> ZydraResult<Vec<LogEntry>>;
    async fn http_traffic(&self, instance: &str, limit: usize)
        -> ZydraResult<Vec<HttpTrafficEntry>>;
    async fn add_hook(&self, instance: &str, hook: HookSpec) -> ZydraResult<()>;
    async fn remove_hook(&self, instance: &str, hook_id: &str) -> ZydraResult<()>;
    async fn list_hooks(&self, instance: &str) -> ZydraResult<Vec<HookSpec>>;
    async fn set_privileged(&self, instance: &str, enabled: bool) -> ZydraResult<()>;
}
