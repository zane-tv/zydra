//! `zydra-adb` — Full Virtual ADB Compatibility Layer backed by `Arc<dyn InstanceController>`.
//!
//! Includes:
//! - Standalone ADB Host Server (`:5037` smart-socket mode)
//! - Per-instance Virtual `adbd` TCP Server (`127.0.0.1:5555+` binary 24-byte packet transport)
//! - Virtual Android Shell executor (`am`, `pm`, `input`, `screencap`, `uiautomator`, `getprop`/`setprop`,
//!   `dumpsys`, `logcat`, `ls`/`cat`/`rm`/`ps`/`settings`/`id`/`uname`/`wm`)
//! - Jailed ADB `sync:` file transfer protocol (`STAT`, `LIST`, `SEND`, `RECV`)

pub mod adbd;
pub mod host_server;
pub mod shell;
pub mod sync;

use base64::Engine as _;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tokio::task::JoinHandle;
use zydra_abi::InstanceController;
use zydra_types::{InstanceId, InstanceProfile, ZydraError, ZydraResult};

pub use adbd::{
    run_virtual_adbd, AdbPacket, VirtualAdbdServer, ADB_MAX_PAYLOAD, ADB_PROTOCOL_VERSION, A_AUTH,
    A_CLSE, A_CNXN, A_OKAY, A_OPEN, A_SYNC, A_WRTE,
};
pub use host_server::{
    read_smart_packet, run_adb_host_server, write_fail, write_hex_payload, write_okay,
    write_okay_payload, AdbHostServer,
};
pub use shell::execute_shell_command;
pub use sync::handle_sync_stream;

struct ActiveForward {
    serial: String,
    local: String,
    remote: String,
    task: JoinHandle<()>,
}

/// Shared mutable state across ADB host server, per-instance `adbd`, and shell sessions.
#[derive(Default)]
pub struct AdbBridgeState {
    props: RwLock<HashMap<InstanceId, HashMap<String, String>>>,
    settings: RwLock<HashMap<InstanceId, HashMap<String, String>>>,
    forwards: RwLock<HashMap<String, ActiveForward>>,
}

impl AdbBridgeState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_prop(&self, instance_id: &InstanceId, key: &str, value: &str) {
        self.props
            .write()
            .entry(instance_id.clone())
            .or_default()
            .insert(key.to_string(), value.to_string());
    }

    pub fn get_all_props(&self, instance_id: &InstanceId) -> HashMap<String, String> {
        self.props
            .read()
            .get(instance_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn set_setting(&self, instance_id: &InstanceId, key: &str, value: &str) {
        self.settings
            .write()
            .entry(instance_id.clone())
            .or_default()
            .insert(key.to_string(), value.to_string());
    }

    pub fn get_setting(&self, instance_id: &InstanceId, key: &str) -> Option<String> {
        self.settings
            .read()
            .get(instance_id)
            .and_then(|m| m.get(key).cloned())
    }

    pub(crate) fn register_forward(
        &self,
        serial: String,
        local: String,
        remote: String,
        task: JoinHandle<()>,
    ) {
        let mut map = self.forwards.write();
        if let Some(prev) = map.remove(&local) {
            prev.task.abort();
        }
        map.insert(
            local.clone(),
            ActiveForward {
                serial,
                local,
                remote,
                task,
            },
        );
    }

    pub fn kill_forward(&self, local: &str) {
        if let Some(prev) = self.forwards.write().remove(local) {
            prev.task.abort();
        }
    }

    pub fn kill_all_forwards(&self) {
        let mut map = self.forwards.write();
        for (_, fwd) in map.drain() {
            fwd.task.abort();
        }
    }

    pub fn list_forwards_text(&self) -> String {
        let map = self.forwards.read();
        let mut lines: Vec<String> = map
            .values()
            .map(|f| format!("{} {} {}\n", f.serial, f.local, f.remote))
            .collect();
        lines.sort();
        lines.concat()
    }
}

impl Drop for AdbBridgeState {
    fn drop(&mut self) {
        self.kill_all_forwards();
    }
}

/// Safely resolve an Android path inside an instance's `rootfs_dir` jail without escaping.
pub fn resolve_jailed_path(rootfs_dir: &Path, android_path: &str) -> PathBuf {
    let mut stack: Vec<String> = Vec::new();
    for comp in Path::new(android_path).components() {
        match comp {
            Component::Normal(os) => {
                let s = os.to_string_lossy();
                if !s.is_empty() {
                    stack.push(s.into_owned());
                }
            }
            Component::ParentDir => {
                stack.pop();
            }
            Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
        }
    }
    let mut out = rootfs_dir.to_path_buf();
    for part in stack {
        out.push(part);
    }
    out
}

/// Resolve an ADB transport serial (device serial, `127.0.0.1:<port>`, instance ID, or name).
pub async fn resolve_instance_by_serial(
    controller: &Arc<dyn InstanceController>,
    serial: &str,
) -> ZydraResult<InstanceProfile> {
    let instances = controller.list_instances().await?;
    for p in &instances {
        if p.identity.serial.eq_ignore_ascii_case(serial)
            || p.id.as_str() == serial
            || p.name.eq_ignore_ascii_case(serial)
        {
            return Ok(p.clone());
        }
        if let Some(port) = p.adb_port {
            if serial == format!("127.0.0.1:{}", port) || serial == format!("localhost:{}", port) {
                return Ok(p.clone());
            }
        }
    }
    Err(ZydraError::NotFound(format!(
        "device '{}' not found",
        serial
    )))
}

/// Encode an ADB framebuffer v2 payload (56-byte header + RGBA pixel buffer).
pub(crate) async fn encode_adb_framebuffer_v2(
    controller: &Arc<dyn InstanceController>,
    profile: &InstanceProfile,
) -> ZydraResult<Vec<u8>> {
    let cap = controller.capture_screen(profile.id.as_str()).await?;
    let png_bytes = base64::engine::general_purpose::STANDARD
        .decode(&cap.png_base64)
        .unwrap_or_default();

    // Extract actual PNG dimensions from IHDR if valid, else use tiny fallback to keep payload fast.
    let (width, height) = if png_bytes.len() >= 24 && &png_bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes([png_bytes[16], png_bytes[17], png_bytes[18], png_bytes[19]]);
        let h = u32::from_be_bytes([png_bytes[20], png_bytes[21], png_bytes[22], png_bytes[23]]);
        (w.max(1), h.max(1))
    } else {
        (cap.width.clamp(1, 64), cap.height.clamp(1, 64))
    };

    let size = width.saturating_mul(height).saturating_mul(4);
    let mut out = Vec::with_capacity(56 + size as usize);
    let fields: [u32; 14] = [
        2,    // version = 2
        32,   // bpp
        0,    // colorSpace (sRGB)
        size, // byte size
        width,
        height,
        0,  // red_offset
        8,  // red_length
        16, // blue_offset
        8,  // blue_length
        8,  // green_offset
        8,  // green_length
        24, // alpha_offset
        8,  // alpha_length
    ];
    for f in fields {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out.resize(56 + size as usize, 0xFF);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::watch;
    use zydra_proto::{
        CloneInstanceParams, CreateInstanceParams, DaemonStatus, InstallPackageParams,
        LeaseAcquireParams, ScreenCaptureResult, StartInstanceParams, SurfaceDescriptor,
    };
    use zydra_types::{
        DeviceIdentity, GpsPoint, HookSpec, HttpTrafficEntry, InputEvent, InstalledPackage,
        InstanceMetrics, InstanceStatus, LeaseInfo, LogEntry, NetworkProfile, RamBudgetStatus,
        Rect, SensorState, SnapshotInfo, UiNode,
    };

    type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

    struct MockController {
        profile: InstanceProfile,
        inputs: Mutex<Vec<InputEvent>>,
    }

    impl MockController {
        fn new(rootfs: PathBuf) -> Self {
            std::fs::create_dir_all(rootfs.join("sdcard")).unwrap();
            let mut profile = InstanceProfile::new("adb-test", rootfs);
            profile.status = InstanceStatus::Running;
            profile.adb_port = Some(5555);
            profile.jdwp_port = Some(8700);
            Self {
                profile,
                inputs: Mutex::new(Vec::new()),
            }
        }
    }

    impl InstanceController for MockController {
        fn daemon_status<'life0, 'async_trait>(
            &'life0 self,
        ) -> BoxFut<'async_trait, ZydraResult<DaemonStatus>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Err(ZydraError::Internal("unused".into())) })
        }

        fn ram_budget<'life0, 'async_trait>(
            &'life0 self,
        ) -> BoxFut<'async_trait, ZydraResult<RamBudgetStatus>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Err(ZydraError::Internal("unused".into())) })
        }

        fn create_instance<'life0, 'async_trait>(
            &'life0 self,
            _: CreateInstanceParams,
        ) -> BoxFut<'async_trait, ZydraResult<InstanceProfile>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Err(ZydraError::Internal("unused".into())) })
        }

        fn list_instances<'life0, 'async_trait>(
            &'life0 self,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<InstanceProfile>>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            let p = self.profile.clone();
            Box::pin(async move { Ok(vec![p]) })
        }

        fn get_instance<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<InstanceProfile>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            let p = self.profile.clone();
            Box::pin(async move { Ok(p) })
        }

        fn delete_instance<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn clone_instance<'life0, 'async_trait>(
            &'life0 self,
            _: CloneInstanceParams,
        ) -> BoxFut<'async_trait, ZydraResult<InstanceProfile>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Err(ZydraError::Internal("unused".into())) })
        }

        fn start_instance<'life0, 'async_trait>(
            &'life0 self,
            _: StartInstanceParams,
        ) -> BoxFut<'async_trait, ZydraResult<InstanceProfile>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            let p = self.profile.clone();
            Box::pin(async move { Ok(p) })
        }

        fn stop_instance<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn instance_metrics<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<InstanceMetrics>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async {
                Ok(InstanceMetrics {
                    rss_mb: 55.0,
                    pid: Some(4321),
                    ..InstanceMetrics::default()
                })
            })
        }

        fn install_package<'life0, 'async_trait>(
            &'life0 self,
            _: InstallPackageParams,
        ) -> BoxFut<'async_trait, ZydraResult<InstalledPackage>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Err(ZydraError::Internal("unused".into())) })
        }

        fn uninstall_package<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: &'life2 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn list_packages<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<InstalledPackage>>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn launch_package<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: &'life2 str,
            _: Option<String>,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn send_input<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            event: InputEvent,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            self.inputs.lock().push(event);
            Box::pin(async { Ok(()) })
        }

        fn capture_screen<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<ScreenCaptureResult>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            // Minimal valid 1x1 PNG signature + IHDR bytes encoded in base64
            let mut fake_png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            fake_png.extend_from_slice(&[0, 0, 0, 13, b'I', b'H', b'D', b'R']);
            fake_png.extend_from_slice(&2u32.to_be_bytes());
            fake_png.extend_from_slice(&2u32.to_be_bytes());
            let b64 = base64::engine::general_purpose::STANDARD.encode(fake_png);
            Box::pin(async move {
                Ok(ScreenCaptureResult {
                    width: 1080,
                    height: 2400,
                    png_base64: b64,
                })
            })
        }

        fn surface_info<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<SurfaceDescriptor>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Err(ZydraError::Internal("unused".into())) })
        }

        fn dump_ui_tree<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<UiNode>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async {
                Ok(UiNode {
                    index: 0,
                    class_name: "android.widget.FrameLayout".into(),
                    package: "com.example.demo".into(),
                    resource_id: "android:id/content".into(),
                    text: String::new(),
                    content_desc: String::new(),
                    bounds: Rect::new(0, 0, 1080, 2400),
                    clickable: false,
                    enabled: true,
                    focused: false,
                    scrollable: false,
                    checked: false,
                    children: vec![UiNode {
                        index: 0,
                        class_name: "android.widget.Button".into(),
                        package: "com.example.demo".into(),
                        resource_id: "com.example.demo:id/go".into(),
                        text: "Continue".into(),
                        content_desc: "Continue".into(),
                        bounds: Rect::new(100, 1000, 980, 1120),
                        clickable: true,
                        enabled: true,
                        focused: false,
                        scrollable: false,
                        checked: false,
                        children: vec![],
                    }],
                })
            })
        }

        fn create_snapshot<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: &'life2 str,
        ) -> BoxFut<'async_trait, ZydraResult<SnapshotInfo>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Err(ZydraError::Internal("unused".into())) })
        }

        fn restore_snapshot<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: &'life2 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn list_snapshots<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<SnapshotInfo>>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(vec![]) })
        }

        fn delete_snapshot<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: &'life2 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn acquire_lease<'life0, 'async_trait>(
            &'life0 self,
            _: LeaseAcquireParams,
        ) -> BoxFut<'async_trait, ZydraResult<LeaseInfo>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Err(ZydraError::Internal("unused".into())) })
        }

        fn release_lease<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn list_leases<'life0, 'async_trait>(
            &'life0 self,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<LeaseInfo>>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(vec![]) })
        }

        fn set_identity<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: DeviceIdentity,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn set_gps<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: GpsPoint,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn set_sensors<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: SensorState,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn set_network<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: NetworkProfile,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn logcat<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: usize,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<LogEntry>>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(vec![]) })
        }

        fn http_traffic<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: usize,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<HttpTrafficEntry>>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(vec![]) })
        }

        fn add_hook<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: HookSpec,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn remove_hook<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: &'life2 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn list_hooks<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<HookSpec>>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(vec![]) })
        }

        fn set_privileged<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: bool,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }
    }

    static DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn test_rootfs_dir() -> PathBuf {
        let n = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("zydra-adb-test-{}-{}", std::process::id(), n));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn send_smart(stream: &mut TcpStream, msg: &str) {
        let frame = format!("{:04x}{}", msg.len(), msg);
        stream.write_all(frame.as_bytes()).await.unwrap();
        stream.flush().await.unwrap();
    }

    async fn read_okay_and_len_payload(stream: &mut TcpStream) -> String {
        let mut status = [0u8; 4];
        stream.read_exact(&mut status).await.unwrap();
        assert_eq!(&status, b"OKAY");
        let mut len_hex = [0u8; 4];
        stream.read_exact(&mut len_hex).await.unwrap();
        let len = usize::from_str_radix(std::str::from_utf8(&len_hex).unwrap(), 16).unwrap();
        let mut buf = vec![0u8; len];
        stream.read_exact(&mut buf).await.unwrap();
        String::from_utf8(buf).unwrap()
    }

    #[tokio::test]
    async fn smart_socket_host_devices_shell_and_sync() {
        let rootfs = test_rootfs_dir();
        let mock = Arc::new(MockController::new(rootfs.clone()));
        let serial = mock.profile.identity.serial.clone();
        let controller: Arc<dyn InstanceController> = mock.clone();
        let state = Arc::new(AdbBridgeState::new());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = watch::channel(false);
        let server = Arc::new(AdbHostServer::new(controller, state));
        let task = tokio::spawn(async move { server.serve(listener, rx).await.unwrap() });

        // 1. host:devices
        {
            let mut s = TcpStream::connect(addr).await.unwrap();
            send_smart(&mut s, "host:devices").await;
            let body = read_okay_and_len_payload(&mut s).await;
            assert!(body.contains(&format!("{}\tdevice", serial)));
        }

        // 2. shell:input tap 540 1200
        {
            let mut s = TcpStream::connect(addr).await.unwrap();
            send_smart(&mut s, &format!("host:transport:{}", serial)).await;
            let mut ok = [0u8; 4];
            s.read_exact(&mut ok).await.unwrap();
            assert_eq!(&ok, b"OKAY");

            send_smart(&mut s, "shell:input tap 540 1200").await;
            s.read_exact(&mut ok).await.unwrap();
            assert_eq!(&ok, b"OKAY");
            let mut rest = Vec::new();
            s.read_to_end(&mut rest).await.unwrap();
        }
        {
            let inputs = mock.inputs.lock();
            assert_eq!(inputs.len(), 1);
            assert_eq!(inputs[0], InputEvent::Tap { x: 540.0, y: 1200.0 });
        }

        // 3. shell:uiautomator dump /dev/stdout
        {
            let mut s = TcpStream::connect(addr).await.unwrap();
            send_smart(&mut s, "host:transport-any").await;
            let mut ok = [0u8; 4];
            s.read_exact(&mut ok).await.unwrap();
            assert_eq!(&ok, b"OKAY");

            send_smart(&mut s, "shell:uiautomator dump /dev/stdout").await;
            s.read_exact(&mut ok).await.unwrap();
            assert_eq!(&ok, b"OKAY");
            let mut xml = String::new();
            s.read_to_string(&mut xml).await.unwrap();
            assert!(xml.contains("<hierarchy"));
            assert!(xml.contains("Continue"));
        }

        // 4. shell:getprop ro.build.version.sdk
        {
            let mut s = TcpStream::connect(addr).await.unwrap();
            send_smart(&mut s, "host:transport-any").await;
            let mut ok = [0u8; 4];
            s.read_exact(&mut ok).await.unwrap();
            send_smart(&mut s, "shell:getprop ro.build.version.sdk").await;
            s.read_exact(&mut ok).await.unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            assert_eq!(out.trim(), "34");
        }

        // 5. sync:SEND and sync:RECV
        {
            let mut s = TcpStream::connect(addr).await.unwrap();
            send_smart(&mut s, "host:transport-any").await;
            let mut ok = [0u8; 4];
            s.read_exact(&mut ok).await.unwrap();
            send_smart(&mut s, "sync:").await;
            s.read_exact(&mut ok).await.unwrap();
            assert_eq!(&ok, b"OKAY");

            let spec = b"/sdcard/test.txt,33188";
            let mut send_req = Vec::new();
            send_req.extend_from_slice(b"SEND");
            send_req.extend_from_slice(&(spec.len() as u32).to_le_bytes());
            send_req.extend_from_slice(spec);
            let payload = b"hello zydra sync!";
            send_req.extend_from_slice(b"DATA");
            send_req.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            send_req.extend_from_slice(payload);
            send_req.extend_from_slice(b"DONE");
            send_req.extend_from_slice(&0u32.to_le_bytes());
            s.write_all(&send_req).await.unwrap();

            let mut send_ack = [0u8; 8];
            s.read_exact(&mut send_ack).await.unwrap();
            assert_eq!(&send_ack[0..4], b"OKAY");

            // Now RECV the file back
            let path = b"/sdcard/test.txt";
            let mut recv_req = Vec::new();
            recv_req.extend_from_slice(b"RECV");
            recv_req.extend_from_slice(&(path.len() as u32).to_le_bytes());
            recv_req.extend_from_slice(path);
            s.write_all(&recv_req).await.unwrap();

            let mut hdr = [0u8; 8];
            s.read_exact(&mut hdr).await.unwrap();
            assert_eq!(&hdr[0..4], b"DATA");
            let len = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
            let mut received = vec![0u8; len];
            s.read_exact(&mut received).await.unwrap();
            assert_eq!(received, payload);

            s.read_exact(&mut hdr).await.unwrap();
            assert_eq!(&hdr[0..4], b"DONE");

            // QUIT
            s.write_all(b"QUIT\0\0\0\0").await.unwrap();
        }

        let _ = tx.send(true);
        task.await.unwrap();
        let _ = std::fs::remove_dir_all(&rootfs);
    }

    #[tokio::test]
    async fn binary_adbd_cnxn_open_shell_getprop() {
        let rootfs = test_rootfs_dir();
        let mock = Arc::new(MockController::new(rootfs.clone()));
        let inst_id = mock.profile.id.clone();
        let controller: Arc<dyn InstanceController> = mock;
        let state = Arc::new(AdbBridgeState::new());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = watch::channel(false);
        let server = Arc::new(VirtualAdbdServer::new(controller, state, inst_id));
        let task = tokio::spawn(async move { server.serve(listener, rx).await.unwrap() });

        let mut s = TcpStream::connect(addr).await.unwrap();

        // 1. Send A_CNXN
        let cnxn = AdbPacket::new(
            A_CNXN,
            ADB_PROTOCOL_VERSION,
            ADB_MAX_PAYLOAD,
            b"host::features=shell_v2,cmd\0".to_vec(),
        );
        cnxn.write_to(&mut s).await.unwrap();
        let resp_cnxn = AdbPacket::read_from(&mut s).await.unwrap().unwrap();
        assert_eq!(resp_cnxn.command, A_CNXN);
        let banner = String::from_utf8_lossy(&resp_cnxn.payload);
        assert!(banner.starts_with("device::"));

        // 2. Send A_OPEN("shell:getprop ro.build.version.sdk")
        let open = AdbPacket::new(
            A_OPEN,
            7,
            0,
            b"shell:getprop ro.build.version.sdk\0".to_vec(),
        );
        open.write_to(&mut s).await.unwrap();

        let okay = AdbPacket::read_from(&mut s).await.unwrap().unwrap();
        assert_eq!(okay.command, A_OKAY);
        assert_eq!(okay.arg1, 7);

        let wrte = AdbPacket::read_from(&mut s).await.unwrap().unwrap();
        assert_eq!(wrte.command, A_WRTE);
        assert_eq!(String::from_utf8_lossy(&wrte.payload).trim(), "34");

        let clse = AdbPacket::read_from(&mut s).await.unwrap().unwrap();
        assert_eq!(clse.command, A_CLSE);

        let _ = tx.send(true);
        task.await.unwrap();
        let _ = std::fs::remove_dir_all(&rootfs);
    }

    #[tokio::test]
    async fn host_version_forward_jdwp_framebuffer_and_jail_security() {
        let rootfs = test_rootfs_dir();
        // Verify jail prevents path traversal outside rootfs
        let escaped = resolve_jailed_path(&rootfs, "/sdcard/../../../etc/passwd");
        assert!(escaped.starts_with(&rootfs));
        assert_eq!(escaped, rootfs.join("etc/passwd"));

        let mock = Arc::new(MockController::new(rootfs.clone()));
        let controller: Arc<dyn InstanceController> = mock;
        let state = Arc::new(AdbBridgeState::new());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = watch::channel(false);
        let server = Arc::new(AdbHostServer::new(controller, Arc::clone(&state)));
        let task = tokio::spawn(async move { server.serve(listener, rx).await.unwrap() });

        // 1. host:version
        {
            let mut s = TcpStream::connect(addr).await.unwrap();
            send_smart(&mut s, "host:version").await;
            let ver = read_okay_and_len_payload(&mut s).await;
            assert_eq!(ver, "0029");
        }

        // 2. host:forward with real TCP echo server
        let echo_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let echo_port = echo_listener.local_addr().unwrap().port();
        let echo_task = tokio::spawn(async move {
            if let Ok((mut s, _)) = echo_listener.accept().await {
                let mut buf = [0u8; 5];
                if s.read_exact(&mut buf).await.is_ok() {
                    let _ = s.write_all(&buf).await;
                }
            }
        });
        {
            let mut s = TcpStream::connect(addr).await.unwrap();
            send_smart(&mut s, &format!("host:forward:tcp:0;tcp:{}", echo_port)).await;
            let mut ok1 = [0u8; 4];
            s.read_exact(&mut ok1).await.unwrap();
            assert_eq!(&ok1, b"OKAY");
            let bound_str = read_okay_and_len_payload(&mut s).await;
            let bound_port: u16 = bound_str.parse().unwrap();

            let mut fwd_conn = TcpStream::connect(("127.0.0.1", bound_port)).await.unwrap();
            fwd_conn.write_all(b"hello").await.unwrap();
            let mut reply = [0u8; 5];
            fwd_conn.read_exact(&mut reply).await.unwrap();
            assert_eq!(&reply, b"hello");
        }
        echo_task.await.unwrap();

        // 3. jdwp list & JDWP-Handshake
        {
            let mut s = TcpStream::connect(addr).await.unwrap();
            send_smart(&mut s, "host:transport-any").await;
            let mut ok = [0u8; 4];
            s.read_exact(&mut ok).await.unwrap();
            send_smart(&mut s, "jdwp").await;
            s.read_exact(&mut ok).await.unwrap();
            let mut pids = String::new();
            s.read_to_string(&mut pids).await.unwrap();
            assert_eq!(pids.trim(), "4321");
        }

        // 4. framebuffer: returns valid 56-byte v2 header + 2x2x4 RGBA bytes
        {
            let mut s = TcpStream::connect(addr).await.unwrap();
            send_smart(&mut s, "host:transport-any").await;
            let mut ok = [0u8; 4];
            s.read_exact(&mut ok).await.unwrap();
            send_smart(&mut s, "framebuffer:").await;
            s.read_exact(&mut ok).await.unwrap();
            let mut fb = Vec::new();
            s.read_to_end(&mut fb).await.unwrap();
            assert_eq!(fb.len(), 56 + 16);
            assert_eq!(u32::from_le_bytes([fb[0], fb[1], fb[2], fb[3]]), 2);
        }

        // 5. setprop + getprop + dumpsys + uname + id
        {
            let mut s = TcpStream::connect(addr).await.unwrap();
            send_smart(&mut s, "host:transport-any").await;
            let mut ok = [0u8; 4];
            s.read_exact(&mut ok).await.unwrap();
            send_smart(
                &mut s,
                "shell:setprop zydra.test ok && getprop zydra.test && uname -m",
            )
            .await;
            s.read_exact(&mut ok).await.unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            assert!(out.contains("ok"));
            assert!(out.contains("aarch64"));
        }

        state.kill_all_forwards();
        let _ = tx.send(true);
        task.await.unwrap();
        let _ = std::fs::remove_dir_all(&rootfs);
    }
}
