//! Zero-config desktop backend bootstrap and real embedded `ZydraDaemon` integration.
//!
//! On startup, [`DesktopBackend::bootstrap`] checks whether an external `zydrad` daemon is
//! already listening on the configured Unix domain socket (default `~/.zydra/daemon.sock`).
//! - If reachable -> connects via [`ZydraClient`] as `Arc<dyn InstanceController>`.
//! - If unreachable -> launches a full embedded [`ZydraDaemon`] wired with:
//!   - Real APFS Copy-on-Write (`clonefile(2)`) storage and jailed Android 14 rootfs (`zydra-vfs`)
//!   - Real APK / Split APK (`.apk`, `.apks`, `.xapk`, `.apkm`) inspection (`zydra-apk`)
//!   - Real macOS host physical RAM detection (`zydra-sandbox`)
//!   - Background Unix domain socket JSON-RPC 2.0 server (`zydra-daemon`)
//!   - Background Axum REST / WebSocket / Streamable HTTP MCP server on `127.0.0.1:7777` (if free)
//!   - Background ADB host server on `127.0.0.1:5037` (if free)

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot, watch};
use tracing::{debug, info, warn};
use zydra_abi::{InstanceController, RenderBackend};
use zydra_adb::{AdbBridgeState, AdbHostServer};
use zydra_apk::ApkBundle;
use zydra_client::ZydraClient;
use zydra_daemon::{
    ApkMetadata, DaemonConfig, InMemoryMediaHooks, StorageOps, WorkerHandle, WorkerLauncher,
    ZydraDaemon, serve_unix_socket,
};
use zydra_proto::{
    DEFAULT_ADB_BASE_PORT, DEFAULT_ADB_SERVER_PORT, DEFAULT_API_PORT, DEFAULT_JDWP_BASE_PORT,
    ScreenCaptureResult, SurfaceDescriptor, WorkerCommand, WorkerEvent, default_home_dir,
    default_socket_path,
};
use zydra_sandbox::host_total_ram_mb;
use zydra_types::{
    HttpTrafficEntry, InstanceMetrics, InstanceProfile, LaunchMode, LogEntry, UiNode, ZydraError,
    ZydraResult,
};
use zydra_vfs::{JailedVirtualFs, clone_tree_cow, dir_logical_size_bytes};
use zydra_worker::{WorkerRuntime, WorkerRuntimeConfig};

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Startup parameters for [`DesktopBackend::bootstrap`].
#[derive(Debug, Clone)]
pub struct BootstrapConfig {
    pub home_dir: PathBuf,
    pub socket_path: PathBuf,
    pub api_bind: String,
    pub adb_server_port: Option<u16>,
    pub ram_budget_mb: Option<u64>,
    pub host_ram_override_mb: Option<u64>,
    pub start_unix_socket: bool,
    pub start_network_servers: bool,
}

impl Default for BootstrapConfig {
    fn default() -> Self {
        Self {
            home_dir: default_home_dir(),
            socket_path: default_socket_path(),
            api_bind: format!("127.0.0.1:{DEFAULT_API_PORT}"),
            adb_server_port: Some(DEFAULT_ADB_SERVER_PORT),
            ram_budget_mb: None,
            host_ram_override_mb: None,
            start_unix_socket: true,
            start_network_servers: true,
        }
    }
}

impl BootstrapConfig {
    /// Create an isolated configuration rooted under `home_dir` (ideal for tests).
    #[cfg(test)]
    pub fn isolated(home_dir: impl Into<PathBuf>) -> Self {
        let home_dir = home_dir.into();
        let socket_path = home_dir.join("daemon.sock");
        Self {
            home_dir,
            socket_path,
            api_bind: "127.0.0.1:0".to_string(),
            adb_server_port: None,
            ram_budget_mb: None,
            host_ram_override_mb: None,
            start_unix_socket: true,
            start_network_servers: false,
        }
    }
}

/// Active connection topology established during zero-config startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendMode {
    ExternalDaemon {
        socket_path: PathBuf,
    },
    EmbeddedDaemon {
        home_dir: PathBuf,
        socket_path: PathBuf,
        api_bind: Option<String>,
        adb_server_port: Option<u16>,
    },
}

impl BackendMode {
    pub fn summary_label(&self) -> String {
        match self {
            Self::ExternalDaemon { socket_path } => {
                format!("Connected to external zydrad ({})", socket_path.display())
            }
            Self::EmbeddedDaemon {
                api_bind,
                adb_server_port,
                ..
            } => {
                let api = api_bind.as_deref().unwrap_or("api disabled");
                match adb_server_port {
                    Some(adb) => format!("Embedded zydrad ready · REST/MCP {api} · ADB :{adb}"),
                    None => format!("Embedded zydrad ready · REST/MCP {api}"),
                }
            }
        }
    }
}

/// Media recording endpoint dispatching either to external `ZydraClient` or embedded `ZydraDaemon`.
#[derive(Clone)]
pub enum MediaEndpoint {
    Client(Arc<ZydraClient>),
    Embedded(Arc<ZydraDaemon>),
}

impl MediaEndpoint {
    pub async fn start_recording(&self, instance: &str, output_path: &Path) -> ZydraResult<()> {
        match self {
            Self::Client(client) => client.start_recording(instance, output_path).await,
            Self::Embedded(daemon) => daemon.start_recording(instance, output_path).await,
        }
    }

    pub async fn stop_recording(&self, instance: &str) -> ZydraResult<PathBuf> {
        match self {
            Self::Client(client) => client.stop_recording(instance).await,
            Self::Embedded(daemon) => daemon.stop_recording(instance).await,
        }
    }
}

/// Live backend handle shared across the GPUI app and async bridge.
pub struct DesktopBackend {
    pub controller: Arc<dyn InstanceController>,
    pub media: MediaEndpoint,
    pub adb_state: Arc<AdbBridgeState>,
    pub mode: BackendMode,
    pub home_dir: PathBuf,
    shutdown_tx: Option<watch::Sender<bool>>,
}

impl DesktopBackend {
    /// Zero-config startup: connect to an already-running `zydrad`, or seamlessly boot an
    /// embedded `ZydraDaemon` with real APFS CoW, real `ApkBundle` inspection, real host RAM
    /// detection, Unix JSON-RPC socket, Axum REST/WS/MCP (`:7777`), and ADB host server (`:5037`).
    pub async fn bootstrap(config: BootstrapConfig) -> ZydraResult<Self> {
        // 1. Check if an external `zydrad` is already listening on the Unix socket.
        match ZydraClient::connect_with_name(&config.socket_path, "zydra-desktop").await {
            Ok(client) => {
                info!(
                    socket = %config.socket_path.display(),
                    "Connected to existing external zydrad daemon"
                );
                let client = Arc::new(client);
                let controller: Arc<dyn InstanceController> = Arc::clone(&client) as _;
                return Ok(Self {
                    controller,
                    media: MediaEndpoint::Client(client),
                    adb_state: Arc::new(AdbBridgeState::new()),
                    mode: BackendMode::ExternalDaemon {
                        socket_path: config.socket_path,
                    },
                    home_dir: config.home_dir,
                    shutdown_tx: None,
                });
            }
            Err(err) => {
                debug!(
                    socket = %config.socket_path.display(),
                    error = %err,
                    "No external zydrad reachable; starting embedded ZydraDaemon"
                );
            }
        }

        // 2. Probe optional TCP listeners (REST/WS/MCP on :7777 and ADB host server on :5037)
        //    so port conflicts never block Zydra.app launch.
        let mut api_listener: Option<TcpListener> = None;
        let mut bound_api_addr: Option<String> = None;
        let mut adb_listener: Option<TcpListener> = None;
        let mut bound_adb_port: Option<u16> = None;

        if config.start_network_servers {
            match TcpListener::bind(&config.api_bind).await {
                Ok(listener) => {
                    if let Ok(addr) = listener.local_addr() {
                        bound_api_addr = Some(addr.to_string());
                    }
                    api_listener = Some(listener);
                }
                Err(err) => {
                    warn!(
                        bind = %config.api_bind,
                        error = %err,
                        "REST/WS/MCP port unavailable; embedded API server skipped"
                    );
                }
            }

            if let Some(adb_port) = config.adb_server_port {
                match TcpListener::bind(("127.0.0.1", adb_port)).await {
                    Ok(listener) => {
                        if let Ok(addr) = listener.local_addr() {
                            bound_adb_port = Some(addr.port());
                        }
                        adb_listener = Some(listener);
                    }
                    Err(err) => {
                        warn!(
                            port = adb_port,
                            error = %err,
                            "ADB server port unavailable; embedded ADB host server skipped"
                        );
                    }
                }
            }
        }

        let daemon_config = DaemonConfig {
            home_dir: config.home_dir.clone(),
            socket_path: config.socket_path.clone(),
            api_bind: bound_api_addr
                .clone()
                .unwrap_or_else(|| config.api_bind.clone()),
            adb_server_port: bound_adb_port,
            ram_budget_mb: config.ram_budget_mb,
            adb_base_port: DEFAULT_ADB_BASE_PORT,
            jdwp_base_port: DEFAULT_JDWP_BASE_PORT,
        };

        let storage = Arc::new(EmbeddedStorageOps::new(config.host_ram_override_mb));
        let launcher = Arc::new(EmbeddedWorkerLauncher::new());
        let media_hooks = Arc::new(InMemoryMediaHooks::new());

        let daemon = Arc::new(ZydraDaemon::with_hooks(
            daemon_config,
            launcher,
            storage,
            media_hooks,
        )?);
        let controller: Arc<dyn InstanceController> = Arc::clone(&daemon) as _;
        let adb_state = Arc::new(AdbBridgeState::new());

        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        // 3. Background Unix domain socket JSON-RPC server (so `zydra` CLI & MCP work immediately!)
        if config.start_unix_socket {
            let daemon_sock = Arc::clone(&daemon);
            let rx_sock = shutdown_rx.clone();
            tokio::spawn(async move {
                if let Err(err) = serve_unix_socket(daemon_sock, rx_sock).await {
                    warn!(error = %err, "Embedded Unix JSON-RPC server stopped with error");
                }
            });
        }

        // 4. Background Axum REST / WebSocket / Streamable HTTP MCP server
        if let Some(listener) = api_listener {
            let ctrl_api = Arc::clone(&controller);
            let rx_api = shutdown_rx.clone();
            tokio::spawn(async move {
                if let Err(err) = zydra_api::serve_with_listener(ctrl_api, listener, None, rx_api).await
                {
                    warn!(error = %err, "Embedded REST/WS/MCP server stopped with error");
                }
            });
        }

        // 5. Background ADB Host Server (:5037 smart-socket mode)
        if let Some(listener) = adb_listener {
            let adb_server = Arc::new(AdbHostServer::new(
                Arc::clone(&controller),
                Arc::clone(&adb_state),
            ));
            let rx_adb = shutdown_rx.clone();
            tokio::spawn(async move {
                if let Err(err) = adb_server.serve(listener, rx_adb).await {
                    warn!(error = %err, "Embedded ADB host server stopped with error");
                }
            });
        }

        // 6. Background ephemeral lease reaper
        {
            let daemon_reap = Arc::clone(&daemon);
            let mut rx_reap = shutdown_rx;
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
                loop {
                    tokio::select! {
                        _ = rx_reap.changed() => {
                            if *rx_reap.borrow() {
                                break;
                            }
                        }
                        _ = tick.tick() => {
                            let _ = daemon_reap.reap_expired_leases().await;
                        }
                    }
                }
            });
        }

        info!(
            home = %config.home_dir.display(),
            socket = %config.socket_path.display(),
            api = ?bound_api_addr,
            adb_port = ?bound_adb_port,
            "Started embedded ZydraDaemon"
        );

        Ok(Self {
            controller,
            media: MediaEndpoint::Embedded(daemon),
            adb_state,
            mode: BackendMode::EmbeddedDaemon {
                home_dir: config.home_dir.clone(),
                socket_path: config.socket_path,
                api_bind: bound_api_addr,
                adb_server_port: bound_adb_port,
            },
            home_dir: config.home_dir,
            shutdown_tx: Some(shutdown_tx),
        })
    }

    /// Signal any embedded background servers (Unix RPC, Axum API, ADB host server) to shut down.
    pub fn shutdown(&self) {
        if let Some(tx) = &self.shutdown_tx {
            let _ = tx.send(true);
        }
    }
}

impl Drop for DesktopBackend {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Real `StorageOps` implementation wiring APFS CoW (`zydra-vfs`), real APK/Split APK parsing
/// (`zydra-apk`), and real host RAM detection (`zydra-sandbox`).
#[derive(Debug, Default)]
pub struct EmbeddedStorageOps {
    host_ram_override_mb: Option<u64>,
}

impl EmbeddedStorageOps {
    pub fn new(host_ram_override_mb: Option<u64>) -> Self {
        Self {
            host_ram_override_mb,
        }
    }
}

impl StorageOps for EmbeddedStorageOps {
    fn clone_dir(&self, src: &Path, dst: &Path) -> ZydraResult<bool> {
        if !src.exists() {
            std::fs::create_dir_all(dst)?;
            return Ok(false);
        }
        clone_tree_cow(src, dst)
    }

    fn inspect_apk(&self, apk_path: &Path) -> ZydraResult<ApkMetadata> {
        let meta = std::fs::metadata(apk_path).map_err(|err| {
            ZydraError::NotFound(format!(
                "package '{}' not readable: {err}",
                apk_path.display()
            ))
        })?;
        if !meta.is_file() {
            return Err(ZydraError::Format(format!(
                "package path '{}' is not a regular file",
                apk_path.display()
            )));
        }

        let bundle = ApkBundle::load_arm64(apk_path)?;
        Ok(ApkMetadata {
            package_name: bundle.manifest.package.clone(),
            label: bundle.app_label(),
            version_name: bundle.manifest.version_name.clone(),
            version_code: bundle.manifest.version_code,
            main_activity: bundle.manifest.main_activity.clone(),
            split_apks: bundle.split_apks.clone(),
            has_native_arm64: bundle.has_native_arm64(),
            size_bytes: bundle.size_bytes,
        })
    }

    fn host_total_ram_mb(&self) -> u64 {
        self.host_ram_override_mb.unwrap_or_else(host_total_ram_mb)
    }

    fn dir_size_bytes(&self, path: &Path) -> u64 {
        dir_logical_size_bytes(path)
            .unwrap_or_else(|_| zydra_daemon::hooks::compute_path_size_bytes(path))
    }
}

/// Real embedded `WorkerLauncher` that provisions a jailed Android 14 rootfs via
/// [`JailedVirtualFs::open`] and launches a full clean-room [`WorkerRuntime`] backed by
/// [`zydra_render_2d::PureRustRenderer`], real `resources.arsc` + binary AXML layout inflation,
/// decoded APK icons/drawables, Rust DEX VM + Cranelift JIT, and ARM64 ELF/Bionic runtime.
#[derive(Debug, Default)]
pub struct EmbeddedWorkerLauncher;

impl EmbeddedWorkerLauncher {
    pub fn new() -> Self {
        Self
    }
}

impl WorkerLauncher for EmbeddedWorkerLauncher {
    fn spawn_worker<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        profile: &'life1 InstanceProfile,
        launch_mode: &'life2 LaunchMode,
    ) -> BoxFut<'async_trait, ZydraResult<Arc<dyn WorkerHandle>>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        let profile = profile.clone();
        let launch_mode = launch_mode.clone();
        Box::pin(async move {
            let worker = EmbeddedDesktopWorker::boot(profile, launch_mode).await?;
            Ok(Arc::new(worker) as Arc<dyn WorkerHandle>)
        })
    }
}

enum WorkerActorRequest {
    Command {
        cmd: WorkerCommand,
        reply: oneshot::Sender<ZydraResult<(Vec<WorkerEvent>, SurfaceDescriptor, bool)>>,
    },
    Logcat {
        limit: usize,
        reply: oneshot::Sender<Vec<LogEntry>>,
    },
    HttpTraffic {
        limit: usize,
        reply: oneshot::Sender<Vec<HttpTrafficEntry>>,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

/// Real embedded Android 14 worker backed by a dedicated per-instance OS thread owning
/// [`WorkerRuntime`] + `PureRustRenderer` (`tiny-skia` + `cosmic-text`) with real APK layout
/// inflation and icon/drawable rendering.
///
/// Running `WorkerRuntime` on its own dedicated thread keeps Cranelift JIT (`!Send`) and software
/// rasterization completely sound while preventing heavy APK extraction or rasterization from
/// blocking GPUI or the shared Tokio runtime pool.
struct EmbeddedDesktopWorker {
    tx: mpsc::UnboundedSender<WorkerActorRequest>,
    surface: RwLock<SurfaceDescriptor>,
    shut_down: AtomicBool,
}

impl EmbeddedDesktopWorker {
    async fn boot(profile: InstanceProfile, launch_mode: LaunchMode) -> ZydraResult<Self> {
        let (tx, mut rx) = mpsc::unbounded_channel::<WorkerActorRequest>();
        let (ready_tx, ready_rx) = oneshot::channel::<ZydraResult<SurfaceDescriptor>>();

        let thread_name = format!(
            "zydra-worker-{}",
            profile.id.as_str().chars().take(12).collect::<String>()
        );
        std::thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                let tokio_rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = ready_tx.send(Err(ZydraError::Runtime(format!(
                            "failed to create worker thread runtime: {err}"
                        ))));
                        return;
                    }
                };

                tokio_rt.block_on(async move {
                    let boot_res: ZydraResult<WorkerRuntime> = async {
                        let headless = matches!(launch_mode, LaunchMode::Headless { .. });
                        let vfs = Arc::new(JailedVirtualFs::open(
                            profile.id.clone(),
                            profile.rootfs_dir.clone(),
                            profile.identity.clone(),
                        )?);
                        let mut cfg = WorkerRuntimeConfig::new(profile, headless);
                        cfg.jdwp_port = None;
                        cfg.use_in_memory_clipboard = true;
                        cfg.prefer_gpu = false;

                        let mut runtime = WorkerRuntime::with_vfs(cfg, vfs)?;
                        let _ = runtime
                            .handle_command(WorkerCommand::Launch { mode: launch_mode })
                            .await?;
                        Ok(runtime)
                    }
                    .await;

                    let mut runtime = match boot_res {
                        Ok(rt) => {
                            let surface = rt.renderer().surface_descriptor();
                            let _ = ready_tx.send(Ok(surface));
                            rt
                        }
                        Err(err) => {
                            let _ = ready_tx.send(Err(err));
                            return;
                        }
                    };

                    while let Some(req) = rx.recv().await {
                        match req {
                            WorkerActorRequest::Command { cmd, reply } => {
                                let res = runtime.handle_command(cmd).await.map(|events| {
                                    (
                                        events,
                                        runtime.renderer().surface_descriptor(),
                                        runtime.is_shut_down(),
                                    )
                                });
                                let should_exit = matches!(&res, Ok((_, _, true)));
                                let _ = reply.send(res);
                                if should_exit {
                                    break;
                                }
                            }
                            WorkerActorRequest::Logcat { limit, reply } => {
                                let _ = reply.send(runtime.recent_logs(limit));
                            }
                            WorkerActorRequest::HttpTraffic { limit, reply } => {
                                let _ = reply.send(runtime.recent_http_traffic(limit));
                            }
                            WorkerActorRequest::Shutdown { reply } => {
                                runtime.shutdown().await;
                                let _ = reply.send(());
                                break;
                            }
                        }
                    }

                    if !runtime.is_shut_down() {
                        runtime.shutdown().await;
                    }
                });
            })
            .map_err(|err| {
                ZydraError::Runtime(format!("failed to spawn embedded worker thread: {err}"))
            })?;

        let surface = ready_rx
            .await
            .map_err(|_| ZydraError::Runtime("embedded worker thread terminated during boot".into()))??;

        Ok(Self {
            tx,
            surface: RwLock::new(surface),
            shut_down: AtomicBool::new(false),
        })
    }

    fn sync_surface(&self, next: SurfaceDescriptor) {
        if let Ok(mut guard) = self.surface.write() {
            *guard = next;
        }
    }

    async fn dispatch_command(&self, cmd: WorkerCommand) -> ZydraResult<Vec<WorkerEvent>> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(WorkerActorRequest::Command {
                cmd,
                reply: reply_tx,
            })
            .map_err(|_| ZydraError::Runtime("embedded worker is shut down".into()))?;
        let (events, surface, shut_down) = reply_rx
            .await
            .map_err(|_| ZydraError::Runtime("embedded worker exited unexpectedly".into()))??;
        self.sync_surface(surface);
        if shut_down {
            self.shut_down.store(true, Ordering::Release);
        }
        Ok(events)
    }
}

impl WorkerHandle for EmbeddedDesktopWorker {
    fn pid(&self) -> Option<u32> {
        if self.shut_down.load(Ordering::Acquire) {
            None
        } else {
            Some(std::process::id())
        }
    }

    fn surface_descriptor(&self) -> SurfaceDescriptor {
        self.surface
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    fn send_command<'life0, 'async_trait>(
        &'life0 self,
        cmd: WorkerCommand,
    ) -> BoxFut<'async_trait, ZydraResult<()>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let _ = self.dispatch_command(cmd).await?;
            Ok(())
        })
    }

    fn capture_png<'life0, 'async_trait>(
        &'life0 self,
    ) -> BoxFut<'async_trait, ZydraResult<ScreenCaptureResult>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let events = self.dispatch_command(WorkerCommand::CapturePng).await?;
            for ev in events {
                if let WorkerEvent::PngCaptured {
                    width,
                    height,
                    png_base64,
                } = ev
                {
                    return Ok(ScreenCaptureResult {
                        width,
                        height,
                        png_base64,
                    });
                }
            }
            Err(ZydraError::Runtime(
                "worker did not return PngCaptured event".into(),
            ))
        })
    }

    fn dump_ui_tree<'life0, 'async_trait>(
        &'life0 self,
    ) -> BoxFut<'async_trait, ZydraResult<UiNode>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let events = self.dispatch_command(WorkerCommand::DumpUiTree).await?;
            for ev in events {
                if let WorkerEvent::UiTree { root } = ev {
                    return Ok(root);
                }
            }
            Err(ZydraError::Runtime(
                "worker did not return UiTree event".into(),
            ))
        })
    }

    fn metrics<'life0, 'async_trait>(
        &'life0 self,
    ) -> BoxFut<'async_trait, ZydraResult<InstanceMetrics>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let events = self.dispatch_command(WorkerCommand::GetMetrics).await?;
            for ev in events {
                if let WorkerEvent::Metrics { metrics } = ev {
                    return Ok(metrics);
                }
            }
            Err(ZydraError::Runtime(
                "worker did not return Metrics event".into(),
            ))
        })
    }

    fn logcat<'life0, 'async_trait>(
        &'life0 self,
        limit: usize,
    ) -> BoxFut<'async_trait, ZydraResult<Vec<LogEntry>>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let (reply_tx, reply_rx) = oneshot::channel();
            if self
                .tx
                .send(WorkerActorRequest::Logcat {
                    limit,
                    reply: reply_tx,
                })
                .is_err()
            {
                return Ok(Vec::new());
            }
            Ok(reply_rx.await.unwrap_or_default())
        })
    }

    fn http_traffic<'life0, 'async_trait>(
        &'life0 self,
        limit: usize,
    ) -> BoxFut<'async_trait, ZydraResult<Vec<HttpTrafficEntry>>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let (reply_tx, reply_rx) = oneshot::channel();
            if self
                .tx
                .send(WorkerActorRequest::HttpTraffic {
                    limit,
                    reply: reply_tx,
                })
                .is_err()
            {
                return Ok(Vec::new());
            }
            Ok(reply_rx.await.unwrap_or_default())
        })
    }

    fn shutdown<'life0, 'async_trait>(&'life0 self) -> BoxFut<'async_trait, ZydraResult<()>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let (reply_tx, reply_rx) = oneshot::channel();
            if self
                .tx
                .send(WorkerActorRequest::Shutdown { reply: reply_tx })
                .is_ok()
            {
                let _ = reply_rx.await;
            }
            self.shut_down.store(true, Ordering::Release);
            Ok(())
        })
    }
}

/// Sync `/system/build.prop` inside an instance's jailed rootfs when identity updates locally.
pub fn sync_local_rootfs_identity(profile: &InstanceProfile) {
    if profile.rootfs_dir.exists() {
        if let Err(err) = JailedVirtualFs::from_profile(profile) {
            debug!(
                instance_id = %profile.id,
                error = %err,
                "Skipped local VFS build.prop sync"
            );
        }
    }
}
