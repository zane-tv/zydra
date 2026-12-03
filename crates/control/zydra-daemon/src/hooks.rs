//! Pluggable daemon hooks (`WorkerLauncher`, `StorageOps`, `MediaHooks`) plus
//! clean built-in local/in-process fallbacks so `zydra-daemon` runs standalone.

use async_trait::async_trait;
use base64::Engine as _;
use chrono::Utc;
use parking_lot::RwLock;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;
use zydra_proto::{ScreenCaptureResult, SurfaceDescriptor, WorkerCommand};
use zydra_types::{
    GpsPoint, HookSpec, HttpTrafficEntry, InputEvent, InstanceMetrics, InstanceProfile, LaunchMode,
    LogEntry, LogLevel, NetworkProfile, Rect, SensorState, UiNode, ZydraError, ZydraResult,
};

const DEFAULT_HOST_RAM_MB: u64 = 16_384;
const MAX_IN_MEMORY_LOGS: usize = 2_048;
const MAX_IN_MEMORY_HTTP: usize = 1_024;

/// Metadata extracted from an APK package file prior to installation.
#[derive(Debug, Clone)]
pub struct ApkMetadata {
    pub package_name: String,
    pub label: String,
    pub version_name: String,
    pub version_code: i64,
    pub main_activity: Option<String>,
    pub split_apks: Vec<String>,
    pub has_native_arm64: bool,
    pub size_bytes: u64,
}

/// Pluggable storage, APFS CoW cloning, APK inspection, and host RAM detection hooks.
///
/// Wave 2 (`zydra-daemon-bin`) implements this using `zydra-vfs`, `zydra-apk`, and `zydra-sandbox`.
pub trait StorageOps: Send + Sync {
    /// Clone a directory tree from `src` to `dst`.
    /// Returns `Ok(true)` if APFS copy-on-write (`clonefile`) was used, or `Ok(false)` for regular copy.
    fn clone_dir(&self, src: &Path, dst: &Path) -> ZydraResult<bool>;

    /// Inspect an APK file to extract package name, version, label, and ABI metadata.
    fn inspect_apk(&self, apk_path: &Path) -> ZydraResult<ApkMetadata>;

    /// Detect host physical RAM in megabytes.
    fn host_total_ram_mb(&self) -> u64;

    /// Compute total size in bytes of a file or directory tree.
    fn dir_size_bytes(&self, path: &Path) -> u64 {
        compute_path_size_bytes(path)
    }
}

/// Handle to a running instance worker (either an out-of-process `zydra-worker` or in-process fallback).
#[async_trait]
pub trait WorkerHandle: Send + Sync {
    fn pid(&self) -> Option<u32>;
    fn surface_descriptor(&self) -> SurfaceDescriptor;
    async fn send_command(&self, cmd: WorkerCommand) -> ZydraResult<()>;
    async fn capture_png(&self) -> ZydraResult<ScreenCaptureResult>;
    async fn dump_ui_tree(&self) -> ZydraResult<UiNode>;
    async fn metrics(&self) -> ZydraResult<InstanceMetrics>;
    async fn logcat(&self, limit: usize) -> ZydraResult<Vec<LogEntry>>;
    async fn http_traffic(&self, limit: usize) -> ZydraResult<Vec<HttpTrafficEntry>>;
    async fn shutdown(&self) -> ZydraResult<()>;
}

/// Pluggable worker process launcher.
///
/// Wave 2 (`zydra-daemon-bin`) plugs in real sandboxed `zydra-worker` child process spawning.
#[async_trait]
pub trait WorkerLauncher: Send + Sync {
    async fn spawn_worker(
        &self,
        profile: &InstanceProfile,
        launch_mode: &LaunchMode,
    ) -> ZydraResult<Arc<dyn WorkerHandle>>;
}

/// Optional media & clipboard bridge hooks for `media.*` RPC methods.
pub trait MediaHooks: Send + Sync {
    fn start_recording(&self, instance: &str, output_path: &Path) -> ZydraResult<()>;
    fn stop_recording(&self, instance: &str) -> ZydraResult<PathBuf>;
    fn clipboard_get(&self) -> ZydraResult<String>;
    fn clipboard_set(&self, text: &str) -> ZydraResult<()>;
}

/// Built-in default `StorageOps` using pure-Rust recursive copy and basic APK inspection.
#[derive(Debug, Default)]
pub struct DefaultStorageOps {
    host_ram_override_mb: Option<u64>,
}

impl DefaultStorageOps {
    pub fn new() -> Self {
        Self {
            host_ram_override_mb: None,
        }
    }

    pub fn with_host_ram_mb(host_ram_mb: u64) -> Self {
        Self {
            host_ram_override_mb: Some(host_ram_mb),
        }
    }
}

impl StorageOps for DefaultStorageOps {
    fn clone_dir(&self, src: &Path, dst: &Path) -> ZydraResult<bool> {
        if !src.exists() {
            std::fs::create_dir_all(dst)?;
            return Ok(false);
        }
        copy_dir_recursive(src, dst)?;
        Ok(false)
    }

    fn inspect_apk(&self, apk_path: &Path) -> ZydraResult<ApkMetadata> {
        let meta = std::fs::metadata(apk_path).map_err(|err| {
            ZydraError::NotFound(format!("apk '{}' not readable: {}", apk_path.display(), err))
        })?;
        if !meta.is_file() {
            return Err(ZydraError::Format(format!(
                "apk path '{}' is not a file",
                apk_path.display()
            )));
        }

        let stem = apk_path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("app");

        let sanitized: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect();

        let package_name = if sanitized.contains('.') {
            sanitized.clone()
        } else {
            format!("com.zydra.app.{}", sanitized)
        };

        Ok(ApkMetadata {
            package_name: package_name.clone(),
            label: stem.to_string(),
            version_name: "1.0.0".to_string(),
            version_code: 1,
            main_activity: Some(format!("{}.MainActivity", package_name)),
            split_apks: Vec::new(),
            has_native_arm64: false,
            size_bytes: meta.len(),
        })
    }

    fn host_total_ram_mb(&self) -> u64 {
        if let Some(mb) = self.host_ram_override_mb {
            return mb;
        }
        detect_host_ram_mb().unwrap_or(DEFAULT_HOST_RAM_MB)
    }
}

fn detect_host_ram_mb() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        if output.status.success() {
            let text = String::from_utf8(output.stdout).ok()?;
            let bytes: u64 = text.trim().parse().ok()?;
            if bytes > 0 {
                return Some(bytes / (1024 * 1024));
            }
        }
        None
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

pub fn copy_dir_recursive(src: &Path, dst: &Path) -> ZydraResult<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&entry.path(), &dst_path)?;
        } else if file_type.is_file() {
            std::fs::copy(entry.path(), dst_path)?;
        }
    }
    Ok(())
}

pub fn compute_path_size_bytes(path: &Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if meta.is_dir() {
        let Ok(entries) = std::fs::read_dir(path) else {
            return 0;
        };
        return entries
            .flatten()
            .map(|e| compute_path_size_bytes(&e.path()))
            .sum();
    }
    0
}

/// Built-in in-memory media/clipboard hooks.
#[derive(Debug, Default)]
pub struct InMemoryMediaHooks {
    clipboard: RwLock<String>,
    recordings: RwLock<std::collections::HashMap<String, PathBuf>>,
}

impl InMemoryMediaHooks {
    pub fn new() -> Self {
        Self::default()
    }
}

impl MediaHooks for InMemoryMediaHooks {
    fn start_recording(&self, instance: &str, output_path: &Path) -> ZydraResult<()> {
        self.recordings
            .write()
            .insert(instance.to_string(), output_path.to_path_buf());
        Ok(())
    }

    fn stop_recording(&self, instance: &str) -> ZydraResult<PathBuf> {
        self.recordings.write().remove(instance).ok_or_else(|| {
            ZydraError::NotFound(format!(
                "no active recording for instance '{}'",
                instance
            ))
        })
    }

    fn clipboard_get(&self) -> ZydraResult<String> {
        Ok(self.clipboard.read().clone())
    }

    fn clipboard_set(&self, text: &str) -> ZydraResult<()> {
        *self.clipboard.write() = text.to_string();
        Ok(())
    }
}

/// Built-in in-process `WorkerLauncher` used for standalone operation and unit tests.
#[derive(Debug, Default)]
pub struct LocalWorkerLauncher;

impl LocalWorkerLauncher {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl WorkerLauncher for LocalWorkerLauncher {
    async fn spawn_worker(
        &self,
        profile: &InstanceProfile,
        launch_mode: &LaunchMode,
    ) -> ZydraResult<Arc<dyn WorkerHandle>> {
        let worker = InProcessWorker::new(profile, launch_mode);
        Ok(Arc::new(worker))
    }
}

struct InProcessWorkerState {
    active_package: String,
    active_activity: String,
    headless: bool,
    gps: GpsPoint,
    sensors: SensorState,
    network: NetworkProfile,
    hooks: Vec<HookSpec>,
    privileged: bool,
    installed_packages: Vec<String>,
    logs: VecDeque<LogEntry>,
    http_traffic: VecDeque<HttpTrafficEntry>,
    input_history: Vec<InputEvent>,
    frame_count: u64,
    generation: u64,
    shut_down: bool,
}

/// Clean in-process virtual Android worker implementing `WorkerHandle`.
pub struct InProcessWorker {
    profile_id: zydra_types::InstanceId,
    width: u32,
    height: u32,
    boot_ms: u64,
    pid: u32,
    state: RwLock<InProcessWorkerState>,
}

static SYNTHETIC_PID_COUNTER: AtomicU64 = AtomicU64::new(40_000);

impl InProcessWorker {
    pub fn new(profile: &InstanceProfile, launch_mode: &LaunchMode) -> Self {
        let started = Instant::now();
        let pid = SYNTHETIC_PID_COUNTER.fetch_add(1, Ordering::Relaxed) as u32;
        let (active_package, active_activity, headless) = match launch_mode {
            LaunchMode::DirectApk { package, activity } => (
                package.clone(),
                activity
                    .clone()
                    .unwrap_or_else(|| format!("{}.MainActivity", package)),
                false,
            ),
            LaunchMode::MiniLauncher => (
                "com.zydra.launcher".to_string(),
                "com.zydra.launcher.MiniLauncherActivity".to_string(),
                false,
            ),
            LaunchMode::Headless { package } => (
                package
                    .clone()
                    .unwrap_or_else(|| "com.zydra.launcher".to_string()),
                "HeadlessActivity".to_string(),
                true,
            ),
        };

        let mut logs = VecDeque::with_capacity(64);
        logs.push_back(LogEntry {
            timestamp_ms: Utc::now().timestamp_millis(),
            level: LogLevel::Info,
            tag: "ZydraWorker".to_string(),
            pid,
            tid: pid,
            message: format!(
                "Booted instance {} ({}) package={} headless={}",
                profile.name, profile.id, active_package, headless
            ),
        });

        let installed_packages = profile
            .installed_packages
            .iter()
            .map(|p| p.package_name.clone())
            .collect();

        let boot_ms = started.elapsed().as_millis().max(1) as u64;

        Self {
            profile_id: profile.id.clone(),
            width: profile.identity.screen_width,
            height: profile.identity.screen_height,
            boot_ms,
            pid,
            state: RwLock::new(InProcessWorkerState {
                active_package,
                active_activity,
                headless,
                gps: profile.gps,
                sensors: profile.sensors,
                network: profile.network.clone(),
                hooks: Vec::new(),
                privileged: profile.privileged_mode,
                installed_packages,
                logs,
                http_traffic: VecDeque::new(),
                input_history: Vec::new(),
                frame_count: 1,
                generation: 1,
                shut_down: false,
            }),
        }
    }

    fn push_log(state: &mut InProcessWorkerState, pid: u32, level: LogLevel, tag: &str, msg: String) {
        if state.logs.len() >= MAX_IN_MEMORY_LOGS {
            state.logs.pop_front();
        }
        state.logs.push_back(LogEntry {
            timestamp_ms: Utc::now().timestamp_millis(),
            level,
            tag: tag.to_string(),
            pid,
            tid: pid,
            message: msg,
        });
    }
}

#[async_trait]
impl WorkerHandle for InProcessWorker {
    fn pid(&self) -> Option<u32> {
        if self.state.read().shut_down {
            None
        } else {
            Some(self.pid)
        }
    }

    fn surface_descriptor(&self) -> SurfaceDescriptor {
        let state = self.state.read();
        SurfaceDescriptor {
            instance_id: self.profile_id.clone(),
            io_surface_id: None,
            shm_path: None,
            width: self.width,
            height: self.height,
            stride_bytes: self.width * 4,
            generation: state.generation,
            headless: state.headless,
        }
    }

    async fn send_command(&self, cmd: WorkerCommand) -> ZydraResult<()> {
        let mut state = self.state.write();
        if state.shut_down {
            return Err(ZydraError::Runtime("worker has already shut down".into()));
        }
        match cmd {
            WorkerCommand::Launch { mode } => {
                match mode {
                    LaunchMode::DirectApk { package, activity } => {
                        state.active_package = package.clone();
                        state.active_activity =
                            activity.unwrap_or_else(|| format!("{}.MainActivity", package));
                        state.headless = false;
                    }
                    LaunchMode::MiniLauncher => {
                        state.active_package = "com.zydra.launcher".to_string();
                        state.active_activity =
                            "com.zydra.launcher.MiniLauncherActivity".to_string();
                        state.headless = false;
                    }
                    LaunchMode::Headless { package } => {
                        if let Some(pkg) = package {
                            state.active_package = pkg;
                        }
                        state.headless = true;
                    }
                }
                state.frame_count += 1;
                state.generation += 1;
                let pkg = state.active_package.clone();
                let act = state.active_activity.clone();
                Self::push_log(
                    &mut state,
                    self.pid,
                    LogLevel::Info,
                    "ActivityManager",
                    format!("Displayed {}/{}", pkg, act),
                );
            }
            WorkerCommand::InstallApk { apk_path } => {
                let name = apk_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("app")
                    .to_string();
                if !state.installed_packages.contains(&name) {
                    state.installed_packages.push(name.clone());
                }
                Self::push_log(
                    &mut state,
                    self.pid,
                    LogLevel::Info,
                    "PackageManager",
                    format!("Installed package from {}", apk_path.display()),
                );
            }
            WorkerCommand::SendInput { event } => {
                Self::push_log(
                    &mut state,
                    self.pid,
                    LogLevel::Debug,
                    "InputDispatcher",
                    format!("Dispatched input {:?}", event),
                );
                state.input_history.push(event);
                state.frame_count += 1;
                state.generation += 1;
            }
            WorkerCommand::CapturePng => {
                state.frame_count += 1;
            }
            WorkerCommand::DumpUiTree => {}
            WorkerCommand::SetHeadless { headless } => {
                state.headless = headless;
            }
            WorkerCommand::UpdateGps { gps } => {
                state.gps = gps;
                Self::push_log(
                    &mut state,
                    self.pid,
                    LogLevel::Debug,
                    "LocationManager",
                    format!("Updated GPS ({:.5}, {:.5})", gps.latitude, gps.longitude),
                );
            }
            WorkerCommand::UpdateSensors { sensors } => {
                state.sensors = sensors;
            }
            WorkerCommand::UpdateNetwork { network } => {
                state.network = network;
            }
            WorkerCommand::AddHook { hook } => {
                state.hooks.retain(|h| h.id != hook.id);
                Self::push_log(
                    &mut state,
                    self.pid,
                    LogLevel::Info,
                    "ZydraHook",
                    format!("Installed hook {} on {}.{}", hook.id, hook.class_name, hook.method_name),
                );
                state.hooks.push(hook);
            }
            WorkerCommand::RemoveHook { hook_id } => {
                state.hooks.retain(|h| h.id != hook_id);
            }
            WorkerCommand::SetPrivileged { enabled } => {
                state.privileged = enabled;
            }
            WorkerCommand::GetMetrics => {}
            WorkerCommand::Shutdown => {
                state.shut_down = true;
            }
        }
        Ok(())
    }

    async fn capture_png(&self) -> ZydraResult<ScreenCaptureResult> {
        let mut state = self.state.write();
        state.frame_count += 1;
        state.generation += 1;
        let png_bytes = encode_solid_rgba_png(4, 4, [0x0A, 0x0A, 0x0A, 0xFF]);
        let png_base64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);
        Ok(ScreenCaptureResult {
            width: self.width,
            height: self.height,
            png_base64,
        })
    }

    async fn dump_ui_tree(&self) -> ZydraResult<UiNode> {
        let state = self.state.read();
        let w = self.width as i32;
        let h = self.height as i32;

        let mut children = vec![UiNode {
            index: 0,
            class_name: "android.widget.TextView".to_string(),
            package: state.active_package.clone(),
            resource_id: format!("{}:id/title", state.active_package),
            text: state.active_activity.clone(),
            content_desc: "Active Activity".to_string(),
            bounds: Rect::new(48, 96, (w - 48).max(100), 180),
            clickable: false,
            enabled: true,
            focused: false,
            scrollable: false,
            checked: false,
            children: Vec::new(),
        }];

        for (idx, pkg) in state.installed_packages.iter().enumerate() {
            let top = 220 + (idx as i32) * 140;
            children.push(UiNode {
                index: idx + 1,
                class_name: "android.widget.Button".to_string(),
                package: state.active_package.clone(),
                resource_id: format!("{}:id/pkg_{}", state.active_package, idx),
                text: pkg.clone(),
                content_desc: format!("Launch {}", pkg),
                bounds: Rect::new(48, top, (w - 48).max(100), top + 112),
                clickable: true,
                enabled: true,
                focused: false,
                scrollable: false,
                checked: false,
                children: Vec::new(),
            });
        }

        Ok(UiNode {
            index: 0,
            class_name: "android.widget.FrameLayout".to_string(),
            package: state.active_package.clone(),
            resource_id: "android:id/content".to_string(),
            text: String::new(),
            content_desc: String::new(),
            bounds: Rect::new(0, 0, w, h),
            clickable: false,
            enabled: true,
            focused: false,
            scrollable: false,
            checked: false,
            children,
        })
    }

    async fn metrics(&self) -> ZydraResult<InstanceMetrics> {
        let state = self.state.read();
        Ok(InstanceMetrics {
            rss_mb: if state.headless { 42.0 } else { 68.0 },
            gc_heap_mb: 16.0,
            cpu_pct: 1.5,
            boot_ms: self.boot_ms,
            fps: if state.headless { 0.0 } else { 60.0 },
            frame_count: state.frame_count,
            active_threads: 4,
            pid: if state.shut_down { None } else { Some(self.pid) },
        })
    }

    async fn logcat(&self, limit: usize) -> ZydraResult<Vec<LogEntry>> {
        let state = self.state.read();
        let len = state.logs.len();
        let take = if limit == 0 { len } else { limit.min(len) };
        let start = len.saturating_sub(take);
        Ok(state.logs.iter().skip(start).cloned().collect())
    }

    async fn http_traffic(&self, limit: usize) -> ZydraResult<Vec<HttpTrafficEntry>> {
        let state = self.state.read();
        let len = state.http_traffic.len();
        let take = if limit == 0 { len } else { limit.min(len) };
        let start = len.saturating_sub(take);
        Ok(state.http_traffic.iter().skip(start).cloned().collect())
    }

    async fn shutdown(&self) -> ZydraResult<()> {
        let mut state = self.state.write();
        state.shut_down = true;
        let excess = state.http_traffic.len().saturating_sub(MAX_IN_MEMORY_HTTP);
        if excess > 0 {
            state.http_traffic.drain(..excess);
        }
        Ok(())
    }
}

/// Pure-Rust minimal spec-compliant RGBA PNG encoder using uncompressed zlib stored blocks.
pub fn encode_solid_rgba_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    // PNG signature
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

    // IHDR chunk
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // color type RGBA
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    write_png_chunk(&mut out, b"IHDR", &ihdr);

    // Raw filtered scanlines: each row starts with filter byte 0 (None)
    let row_len = 1 + (width as usize) * 4;
    let mut raw = Vec::with_capacity(row_len * (height as usize));
    for _ in 0..height {
        raw.push(0u8);
        for _ in 0..width {
            raw.extend_from_slice(&rgba);
        }
    }

    // Zlib stream with uncompressed DEFLATE stored blocks (max 65535 bytes per block)
    let mut zlib = Vec::with_capacity(raw.len() + 16);
    zlib.push(0x78); // CMF: deflate, 32K window
    zlib.push(0x01); // FLG: no dict, check bits valid (0x7801 % 31 == 0)

    let mut offset = 0;
    while offset < raw.len() {
        let chunk_len = (raw.len() - offset).min(65_535);
        let is_final = offset + chunk_len == raw.len();
        zlib.push(if is_final { 0x01 } else { 0x00 });
        let len_u16 = chunk_len as u16;
        let nlen_u16 = !len_u16;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&nlen_u16.to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + chunk_len]);
        offset += chunk_len;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    write_png_chunk(&mut out, b"IDAT", &zlib);
    write_png_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in bytes {
        a = (a + byte as u32) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }
    (b << 16) | a
}
