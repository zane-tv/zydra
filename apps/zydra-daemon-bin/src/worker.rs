//! Subprocess `zydra-worker` launcher communicating via newline-delimited JSON
//! `WorkerCommand` / `WorkerEvent` frames over piped stdin/stdout, with graceful
//! fallback to `LocalWorkerLauncher` when `--in-process` is enabled or no worker binary exists.

use crate::storage::RealStorageOps;
use async_trait::async_trait;
use parking_lot::{Mutex as SyncMutex, RwLock};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{oneshot, Mutex as AsyncMutex, Notify};
use tracing::{debug, info, warn};
use zydra_daemon::{LocalWorkerLauncher, WorkerHandle, WorkerLauncher};
use zydra_proto::{ScreenCaptureResult, SurfaceDescriptor, WorkerCommand, WorkerEvent};
use zydra_sandbox::process_rss_bytes;
use zydra_types::{
    HttpTrafficEntry, InstanceId, InstanceMetrics, InstanceProfile, LaunchMode, LogEntry, UiNode,
    ZydraError, ZydraResult,
};

const MAX_LOG_RING: usize = 2_048;
const MAX_HTTP_RING: usize = 1_024;
const BOOT_READY_TIMEOUT_MS: u64 = 15_000;
const RPC_REPLY_TIMEOUT_SECS: u64 = 15;
const SHUTDOWN_WAIT_MS: u64 = 2_000;

/// Locate the `zydra-worker` binary from an explicit `--worker-bin` override or sibling paths
/// relative to the running `zydrad` executable (including `Zydra.app/Contents/Helpers/`).
pub fn discover_worker_binary(explicit: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        if path.is_file() {
            return Some(path);
        }
        warn!(
            path = %path.display(),
            "explicit --worker-bin does not exist; falling back to in-process worker"
        );
        return None;
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidates = [
                dir.join("zydra-worker"),
                dir.join("../Helpers/zydra-worker"),
                dir.join("../MacOS/zydra-worker"),
                dir.join("../zydra-worker"),
            ];
            for candidate in candidates {
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    None
}

/// Wave-2 `WorkerLauncher` that spawns isolated `zydra-worker` OS processes (with optional
/// macOS Seatbelt `--sandbox`), or delegates cleanly to [`LocalWorkerLauncher`].
pub struct SubprocessWorkerLauncher {
    worker_bin: Option<PathBuf>,
    in_process: bool,
    sandbox: bool,
    fallback: LocalWorkerLauncher,
    adb_notify: Option<Arc<Notify>>,
}

impl SubprocessWorkerLauncher {
    pub fn new(
        worker_bin: Option<PathBuf>,
        in_process: bool,
        sandbox: bool,
        adb_notify: Option<Arc<Notify>>,
    ) -> Self {
        Self {
            worker_bin,
            in_process,
            sandbox,
            fallback: LocalWorkerLauncher::new(),
            adb_notify,
        }
    }

    pub fn worker_bin(&self) -> Option<&Path> {
        self.worker_bin.as_deref()
    }

    pub fn uses_subprocess(&self) -> bool {
        !self.in_process && self.worker_bin.is_some()
    }

    fn notify_adb_supervisor(&self) {
        if let Some(notify) = &self.adb_notify {
            notify.notify_one();
        }
    }
}

#[async_trait]
impl WorkerLauncher for SubprocessWorkerLauncher {
    async fn spawn_worker(
        &self,
        profile: &InstanceProfile,
        launch_mode: &LaunchMode,
    ) -> ZydraResult<Arc<dyn WorkerHandle>> {
        // Always ensure jailed Android 14 rootfs & build.prop exist before booting.
        let _ = RealStorageOps::ensure_instance_rootfs(profile)?;

        if self.in_process || self.worker_bin.is_none() {
            if !self.in_process {
                debug!(
                    instance = %profile.id,
                    "zydra-worker binary unavailable; using LocalWorkerLauncher fallback"
                );
            }
            let inner = self.fallback.spawn_worker(profile, launch_mode).await?;
            self.notify_adb_supervisor();
            return Ok(Arc::new(NotifyingWorkerWrapper {
                inner,
                adb_notify: self.adb_notify.clone(),
            }));
        }

        let bin = self.worker_bin.as_ref().expect("checked above");
        let handle = SubprocessWorkerHandle::spawn(
            bin,
            profile,
            launch_mode,
            self.sandbox,
            self.adb_notify.clone(),
        )
        .await?;
        self.notify_adb_supervisor();
        Ok(Arc::new(handle))
    }
}

/// Thin wrapper around in-process fallback handles so stopping an instance also notifies
/// the dynamic per-instance `VirtualAdbdServer` supervisor immediately.
struct NotifyingWorkerWrapper {
    inner: Arc<dyn WorkerHandle>,
    adb_notify: Option<Arc<Notify>>,
}

#[async_trait]
impl WorkerHandle for NotifyingWorkerWrapper {
    fn pid(&self) -> Option<u32> {
        self.inner.pid()
    }

    fn surface_descriptor(&self) -> SurfaceDescriptor {
        self.inner.surface_descriptor()
    }

    async fn send_command(&self, cmd: WorkerCommand) -> ZydraResult<()> {
        self.inner.send_command(cmd).await
    }

    async fn capture_png(&self) -> ZydraResult<ScreenCaptureResult> {
        self.inner.capture_png().await
    }

    async fn dump_ui_tree(&self) -> ZydraResult<UiNode> {
        self.inner.dump_ui_tree().await
    }

    async fn metrics(&self) -> ZydraResult<InstanceMetrics> {
        self.inner.metrics().await
    }

    async fn logcat(&self, limit: usize) -> ZydraResult<Vec<LogEntry>> {
        self.inner.logcat(limit).await
    }

    async fn http_traffic(&self, limit: usize) -> ZydraResult<Vec<HttpTrafficEntry>> {
        self.inner.http_traffic(limit).await
    }

    async fn shutdown(&self) -> ZydraResult<()> {
        let res = self.inner.shutdown().await;
        if let Some(notify) = &self.adb_notify {
            notify.notify_one();
        }
        res
    }
}

struct PendingWaiters {
    ready: Option<oneshot::Sender<ZydraResult<(u64, SurfaceDescriptor, Option<u16>)>>>,
    png: VecDeque<oneshot::Sender<ZydraResult<ScreenCaptureResult>>>,
    ui_tree: VecDeque<oneshot::Sender<ZydraResult<UiNode>>>,
    metrics: VecDeque<oneshot::Sender<ZydraResult<InstanceMetrics>>>,
}

impl PendingWaiters {
    fn new(
        ready_tx: oneshot::Sender<ZydraResult<(u64, SurfaceDescriptor, Option<u16>)>>,
    ) -> Self {
        Self {
            ready: Some(ready_tx),
            png: VecDeque::new(),
            ui_tree: VecDeque::new(),
            metrics: VecDeque::new(),
        }
    }

    fn fail_all(&mut self, msg: &str) {
        if let Some(tx) = self.ready.take() {
            let _ = tx.send(Err(ZydraError::Runtime(msg.to_string())));
        }
        while let Some(tx) = self.png.pop_front() {
            let _ = tx.send(Err(ZydraError::Runtime(msg.to_string())));
        }
        while let Some(tx) = self.ui_tree.pop_front() {
            let _ = tx.send(Err(ZydraError::Runtime(msg.to_string())));
        }
        while let Some(tx) = self.metrics.pop_front() {
            let _ = tx.send(Err(ZydraError::Runtime(msg.to_string())));
        }
    }

    fn fail_first_pending(&mut self, msg: String) -> bool {
        if let Some(tx) = self.ready.take() {
            let _ = tx.send(Err(ZydraError::Runtime(msg)));
            return true;
        }
        if let Some(tx) = self.png.pop_front() {
            let _ = tx.send(Err(ZydraError::Runtime(msg)));
            return true;
        }
        if let Some(tx) = self.ui_tree.pop_front() {
            let _ = tx.send(Err(ZydraError::Runtime(msg)));
            return true;
        }
        if let Some(tx) = self.metrics.pop_front() {
            let _ = tx.send(Err(ZydraError::Runtime(msg)));
            return true;
        }
        false
    }
}

struct SharedWorkerState {
    instance_id: InstanceId,
    surface: RwLock<SurfaceDescriptor>,
    logs: SyncMutex<VecDeque<LogEntry>>,
    http_traffic: SyncMutex<VecDeque<HttpTrafficEntry>>,
    waiters: SyncMutex<PendingWaiters>,
    exited: AtomicBool,
    exit_notify: Notify,
}

/// Live handle to an out-of-process `zydra-worker` child process.
pub struct SubprocessWorkerHandle {
    os_pid: u32,
    stdin: AsyncMutex<ChildStdin>,
    child: AsyncMutex<Option<Child>>,
    shared: Arc<SharedWorkerState>,
    adb_notify: Option<Arc<Notify>>,
}

impl SubprocessWorkerHandle {
    async fn spawn(
        worker_bin: &Path,
        profile: &InstanceProfile,
        launch_mode: &LaunchMode,
        sandbox: bool,
        adb_notify: Option<Arc<Notify>>,
    ) -> ZydraResult<Self> {
        let profile_path = ensure_profile_json_on_disk(profile)?;
        let is_headless = matches!(launch_mode, LaunchMode::Headless { .. });

        let mut cmd = Command::new(worker_bin);
        cmd.arg("--instance-id")
            .arg(profile.id.as_str())
            .arg("--profile")
            .arg(&profile_path)
            .arg("--rootfs")
            .arg(&profile.rootfs_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true);

        if is_headless {
            cmd.arg("--headless");
        }
        if sandbox {
            cmd.arg("--sandbox");
        }
        if let Some(jdwp_port) = profile.jdwp_port {
            cmd.arg("--jdwp-port").arg(jdwp_port.to_string());
        }

        let mut child = cmd.spawn().map_err(|err| {
            ZydraError::Runtime(format!(
                "failed to spawn zydra-worker '{}': {}",
                worker_bin.display(),
                err
            ))
        })?;

        let os_pid = child.id().unwrap_or(0);
        let child_stdin = child.stdin.take().ok_or_else(|| {
            ZydraError::Internal("spawned zydra-worker missing piped stdin".into())
        })?;
        let child_stdout = child.stdout.take().ok_or_else(|| {
            ZydraError::Internal("spawned zydra-worker missing piped stdout".into())
        })?;

        let initial_surface = SurfaceDescriptor {
            instance_id: profile.id.clone(),
            io_surface_id: None,
            shm_path: None,
            width: profile.identity.screen_width,
            height: profile.identity.screen_height,
            stride_bytes: profile.identity.screen_width.saturating_mul(4),
            generation: 0,
            headless: is_headless,
        };

        let (ready_tx, ready_rx) = oneshot::channel();
        let shared = Arc::new(SharedWorkerState {
            instance_id: profile.id.clone(),
            surface: RwLock::new(initial_surface),
            logs: SyncMutex::new(VecDeque::with_capacity(64)),
            http_traffic: SyncMutex::new(VecDeque::with_capacity(64)),
            waiters: SyncMutex::new(PendingWaiters::new(ready_tx)),
            exited: AtomicBool::new(false),
            exit_notify: Notify::new(),
        });

        let reader_state = Arc::clone(&shared);
        tokio::spawn(async move {
            run_stdout_reader(child_stdout, reader_state).await;
        });

        let handle = Self {
            os_pid,
            stdin: AsyncMutex::new(child_stdin),
            child: AsyncMutex::new(Some(child)),
            shared,
            adb_notify,
        };

        // Kick off worker boot by sending `WorkerCommand::Launch { mode }`.
        if let Err(err) = handle
            .write_command(&WorkerCommand::Launch {
                mode: launch_mode.clone(),
            })
            .await
        {
            let _ = handle.force_kill().await;
            return Err(err);
        }

        // Wait for `WorkerEvent::Ready` within the boot timeout budget.
        let ready = tokio::time::timeout(
            Duration::from_millis(BOOT_READY_TIMEOUT_MS),
            ready_rx,
        )
        .await;

        match ready {
            Ok(Ok(Ok((boot_ms, surface, jdwp_port)))) => {
                *handle.shared.surface.write() = surface;
                info!(
                    instance = %profile.id,
                    pid = os_pid,
                    boot_ms,
                    jdwp_port = ?jdwp_port,
                    sandbox,
                    "zydra-worker subprocess ready"
                );
                Ok(handle)
            }
            Ok(Ok(Err(err))) => {
                let _ = handle.force_kill().await;
                Err(err)
            }
            Ok(Err(_closed)) => {
                let _ = handle.force_kill().await;
                Err(ZydraError::Runtime(format!(
                    "zydra-worker for '{}' exited before reporting Ready",
                    profile.id
                )))
            }
            Err(_elapsed) => {
                let _ = handle.force_kill().await;
                Err(ZydraError::BootTimeout(BOOT_READY_TIMEOUT_MS))
            }
        }
    }

    async fn write_command(&self, cmd: &WorkerCommand) -> ZydraResult<()> {
        if self.shared.exited.load(Ordering::Acquire) {
            return Err(ZydraError::Runtime("worker process has already exited".into()));
        }
        let mut line = serde_json::to_vec(cmd)
            .map_err(|err| ZydraError::Protocol(format!("serialize WorkerCommand: {}", err)))?;
        line.push(b'\n');

        let mut stdin = self.stdin.lock().await;
        stdin.write_all(&line).await.map_err(|err| {
            ZydraError::Runtime(format!("failed writing command to zydra-worker stdin: {}", err))
        })?;
        stdin.flush().await.map_err(|err| {
            ZydraError::Runtime(format!("failed flushing zydra-worker stdin: {}", err))
        })?;
        Ok(())
    }

    async fn force_kill(&self) -> ZydraResult<()> {
        self.shared.exited.store(true, Ordering::Release);
        let mut guard = self.child.lock().await;
        if let Some(mut child) = guard.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        Ok(())
    }
}

async fn run_stdout_reader(
    stdout: tokio::process::ChildStdout,
    shared: Arc<SharedWorkerState>,
) {
    let mut lines = BufReader::new(stdout).lines();

    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let event = match serde_json::from_str::<WorkerEvent>(trimmed) {
            Ok(ev) => ev,
            Err(err) => {
                warn!(
                    instance = %shared.instance_id,
                    error = %err,
                    "ignoring malformed WorkerEvent JSON from zydra-worker"
                );
                continue;
            }
        };

        match event {
            WorkerEvent::Ready {
                boot_ms,
                surface,
                jdwp_port,
            } => {
                *shared.surface.write() = surface.clone();
                if let Some(tx) = shared.waiters.lock().ready.take() {
                    let _ = tx.send(Ok((boot_ms, surface, jdwp_port)));
                }
            }
            WorkerEvent::FrameReady { surface } => {
                *shared.surface.write() = surface;
            }
            WorkerEvent::PngCaptured {
                width,
                height,
                png_base64,
            } => {
                if let Some(tx) = shared.waiters.lock().png.pop_front() {
                    let _ = tx.send(Ok(ScreenCaptureResult {
                        width,
                        height,
                        png_base64,
                    }));
                }
            }
            WorkerEvent::UiTree { root } => {
                if let Some(tx) = shared.waiters.lock().ui_tree.pop_front() {
                    let _ = tx.send(Ok(root));
                }
            }
            WorkerEvent::Metrics { metrics } => {
                if let Some(tx) = shared.waiters.lock().metrics.pop_front() {
                    let _ = tx.send(Ok(metrics));
                }
            }
            WorkerEvent::Log { entry } => {
                let mut logs = shared.logs.lock();
                if logs.len() >= MAX_LOG_RING {
                    logs.pop_front();
                }
                logs.push_back(entry);
            }
            WorkerEvent::HttpTraffic { entry } => {
                let mut http = shared.http_traffic.lock();
                if http.len() >= MAX_HTTP_RING {
                    http.pop_front();
                }
                http.push_back(entry);
            }
            WorkerEvent::Error { message } => {
                warn!(instance = %shared.instance_id, message = %message, "zydra-worker reported error");
                let _ = shared.waiters.lock().fail_first_pending(message);
            }
            WorkerEvent::Exited { code } => {
                debug!(instance = %shared.instance_id, code, "zydra-worker reported Exited");
                shared.exited.store(true, Ordering::Release);
                shared.exit_notify.notify_waiters();
                shared
                    .waiters
                    .lock()
                    .fail_all(&format!("zydra-worker exited with code {}", code));
                break;
            }
        }
    }

    shared.exited.store(true, Ordering::Release);
    shared.exit_notify.notify_waiters();
    shared
        .waiters
        .lock()
        .fail_all("zydra-worker stdout stream closed");
}

fn ensure_profile_json_on_disk(profile: &InstanceProfile) -> ZydraResult<PathBuf> {
    let instance_dir = profile
        .rootfs_dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| profile.rootfs_dir.clone());
    std::fs::create_dir_all(&instance_dir)?;
    let profile_path = instance_dir.join("profile.json");
    if !profile_path.is_file() {
        let raw = serde_json::to_vec_pretty(profile)
            .map_err(|e| ZydraError::Internal(format!("serialize profile.json: {}", e)))?;
        std::fs::write(&profile_path, raw)?;
    }
    Ok(profile_path)
}

#[async_trait]
impl WorkerHandle for SubprocessWorkerHandle {
    fn pid(&self) -> Option<u32> {
        if self.shared.exited.load(Ordering::Acquire) || self.os_pid == 0 {
            None
        } else {
            Some(self.os_pid)
        }
    }

    fn surface_descriptor(&self) -> SurfaceDescriptor {
        self.shared.surface.read().clone()
    }

    async fn send_command(&self, cmd: WorkerCommand) -> ZydraResult<()> {
        self.write_command(&cmd).await
    }

    async fn capture_png(&self) -> ZydraResult<ScreenCaptureResult> {
        let (tx, rx) = oneshot::channel();
        self.shared.waiters.lock().png.push_back(tx);
        if let Err(err) = self.write_command(&WorkerCommand::CapturePng).await {
            let _ = self.shared.waiters.lock().png.pop_back();
            return Err(err);
        }
        match tokio::time::timeout(Duration::from_secs(RPC_REPLY_TIMEOUT_SECS), rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(ZydraError::Runtime("worker exited during CapturePng".into())),
            Err(_) => Err(ZydraError::Runtime("CapturePng timed out".into())),
        }
    }

    async fn dump_ui_tree(&self) -> ZydraResult<UiNode> {
        let (tx, rx) = oneshot::channel();
        self.shared.waiters.lock().ui_tree.push_back(tx);
        if let Err(err) = self.write_command(&WorkerCommand::DumpUiTree).await {
            let _ = self.shared.waiters.lock().ui_tree.pop_back();
            return Err(err);
        }
        match tokio::time::timeout(Duration::from_secs(RPC_REPLY_TIMEOUT_SECS), rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(ZydraError::Runtime("worker exited during DumpUiTree".into())),
            Err(_) => Err(ZydraError::Runtime("DumpUiTree timed out".into())),
        }
    }

    async fn metrics(&self) -> ZydraResult<InstanceMetrics> {
        let (tx, rx) = oneshot::channel();
        self.shared.waiters.lock().metrics.push_back(tx);
        if let Err(err) = self.write_command(&WorkerCommand::GetMetrics).await {
            let _ = self.shared.waiters.lock().metrics.pop_back();
            return Err(err);
        }
        let mut metrics =
            match tokio::time::timeout(Duration::from_secs(RPC_REPLY_TIMEOUT_SECS), rx).await {
                Ok(Ok(res)) => res?,
                Ok(Err(_)) => {
                    return Err(ZydraError::Runtime(
                        "worker exited during GetMetrics".into(),
                    ))
                }
                Err(_) => return Err(ZydraError::Runtime("GetMetrics timed out".into())),
            };

        if metrics.pid.is_none() && self.os_pid != 0 {
            metrics.pid = Some(self.os_pid);
        }
        if metrics.rss_mb <= 0.0 && self.os_pid != 0 {
            if let Ok(bytes) = process_rss_bytes(self.os_pid) {
                metrics.rss_mb = (bytes as f64) / (1024.0 * 1024.0);
            }
        }
        Ok(metrics)
    }

    async fn logcat(&self, limit: usize) -> ZydraResult<Vec<LogEntry>> {
        let logs = self.shared.logs.lock();
        let len = logs.len();
        let take = if limit == 0 { len } else { limit.min(len) };
        let start = len.saturating_sub(take);
        Ok(logs.iter().skip(start).cloned().collect())
    }

    async fn http_traffic(&self, limit: usize) -> ZydraResult<Vec<HttpTrafficEntry>> {
        let traffic = self.shared.http_traffic.lock();
        let len = traffic.len();
        let take = if limit == 0 { len } else { limit.min(len) };
        let start = len.saturating_sub(take);
        Ok(traffic.iter().skip(start).cloned().collect())
    }

    async fn shutdown(&self) -> ZydraResult<()> {
        if !self.shared.exited.load(Ordering::Acquire) {
            let _ = self.write_command(&WorkerCommand::Shutdown).await;
            let _ = tokio::time::timeout(
                Duration::from_millis(SHUTDOWN_WAIT_MS),
                self.shared.exit_notify.notified(),
            )
            .await;
        }

        let mut guard = self.child.lock().await;
        if let Some(mut child) = guard.take() {
            match tokio::time::timeout(Duration::from_millis(500), child.wait()).await {
                Ok(Ok(_)) => {}
                _ => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                }
            }
        }
        self.shared.exited.store(true, Ordering::Release);
        if let Some(notify) = &self.adb_notify {
            notify.notify_one();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;
    use zydra_types::InputEvent;

    #[tokio::test]
    async fn subprocess_worker_launcher_ndjson_roundtrip_and_clean_shutdown() {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "zydrad-worker-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let rootfs = dir.join("inst-1/rootfs");
        std::fs::create_dir_all(&rootfs).unwrap();

        let profile = InstanceProfile::new("subproc-test", rootfs.clone());
        std::fs::write(
            dir.join("inst-1/profile.json"),
            serde_json::to_vec_pretty(&profile).unwrap(),
        )
        .unwrap();

        // Write a tiny POSIX sh mock worker speaking exact newline-delimited WorkerCommand/WorkerEvent JSON.
        let script_path = dir.join("mock-zydra-worker.sh");
        let script = format!(
            r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"cmd":"launch"'*)
      printf '{{"event":"ready","boot_ms":12,"surface":{{"instance_id":"{}","io_surface_id":null,"shm_path":null,"width":1080,"height":2400,"stride_bytes":4320,"generation":1,"headless":true}},"jdwp_port":null}}\n'
      ;;
    *'"cmd":"send_input"'*)
      printf '{{"event":"log","entry":{{"timestamp_ms":1000,"level":"INFO","tag":"MockWorker","pid":42,"tid":42,"message":"tap ok"}}}}\n'
      printf '{{"event":"frame_ready","surface":{{"instance_id":"{}","io_surface_id":null,"shm_path":null,"width":1080,"height":2400,"stride_bytes":4320,"generation":2,"headless":true}}}}\n'
      ;;
    *'"cmd":"capture_png"'*)
      printf '{{"event":"png_captured","width":1080,"height":2400,"png_base64":"iVBORw0KGgo="}}\n'
      ;;
    *'"cmd":"dump_ui_tree"'*)
      printf '{{"event":"ui_tree","root":{{"index":0,"class_name":"android.widget.FrameLayout","package":"com.mock.app","resource_id":"android:id/content","text":"Mock","content_desc":"","bounds":{{"left":0,"top":0,"right":1080,"bottom":2400}},"clickable":false,"enabled":true,"focused":false,"scrollable":false,"checked":false,"children":[]}}}}\n'
      ;;
    *'"cmd":"get_metrics"'*)
      printf '{{"event":"metrics","metrics":{{"rss_mb":48.5,"gc_heap_mb":12.0,"cpu_pct":1.0,"boot_ms":12,"fps":0.0,"frame_count":2,"active_threads":3,"pid":null}}}}\n'
      ;;
    *'"cmd":"shutdown"'*)
      printf '{{"event":"exited","code":0}}\n'
      exit 0
      ;;
  esac
done
"#,
            profile.id, profile.id
        );
        std::fs::write(&script_path, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let launcher = SubprocessWorkerLauncher::new(Some(script_path), false, false, None);
        assert!(launcher.uses_subprocess());

        let worker = launcher
            .spawn_worker(&profile, &LaunchMode::Headless { package: None })
            .await
            .unwrap();
        assert!(worker.pid().is_some());
        assert_eq!(worker.surface_descriptor().generation, 1);

        worker
            .send_command(WorkerCommand::SendInput {
                event: InputEvent::Tap { x: 100.0, y: 200.0 },
            })
            .await
            .unwrap();

        let cap = worker.capture_png().await.unwrap();
        assert_eq!(cap.width, 1080);
        assert_eq!(cap.png_base64, "iVBORw0KGgo=");

        let tree = worker.dump_ui_tree().await.unwrap();
        assert_eq!(tree.package, "com.mock.app");
        assert_eq!(tree.text, "Mock");

        let metrics = worker.metrics().await.unwrap();
        assert_eq!(metrics.boot_ms, 12);
        assert!(metrics.pid.is_some());

        let logs = worker.logcat(10).await.unwrap();
        assert!(logs.iter().any(|l| l.tag == "MockWorker"));
        assert_eq!(worker.surface_descriptor().generation, 2);

        worker.shutdown().await.unwrap();
        assert!(worker.pid().is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn falls_back_gracefully_to_local_worker_when_in_process() {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "zydrad-fallback-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let rootfs = dir.join("inst-fb/rootfs");
        std::fs::create_dir_all(&rootfs).unwrap();
        let profile = InstanceProfile::new("fb-test", rootfs);

        let launcher = SubprocessWorkerLauncher::new(None, true, false, None);
        assert!(!launcher.uses_subprocess());

        let worker = launcher
            .spawn_worker(&profile, &LaunchMode::MiniLauncher)
            .await
            .unwrap();
        assert!(worker.pid().is_some());
        let cap = worker.capture_png().await.unwrap();
        assert_eq!(cap.width, 1080);
        worker.shutdown().await.unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }
}
