//! Multi-thread Tokio async bridge connecting GPUI views (`FleetWorkspaceView` & `FocusPlayerView`)
//! to `Arc<dyn InstanceController>`, `zydra-adb` shell execution, media recording, and a
//! lightweight periodic telemetry/frame poller.

use crate::backend::{BackendMode, BootstrapConfig, DesktopBackend, sync_local_rootfs_identity};
use base64::Engine as _;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::runtime::{Builder as RuntimeBuilder, Runtime};
use tokio::sync::{mpsc, watch};
use tracing::{debug, info, warn};
use zydra_adb::execute_shell_command;
use zydra_device::DevicePreset;
use zydra_proto::{
    CloneInstanceParams, CreateInstanceParams, DaemonStatus, InstallPackageParams,
    StartInstanceParams,
};
use zydra_types::{
    DeviceIdentity, HookSpec, HttpTrafficEntry, InputEvent, InstanceId, InstanceMetrics,
    InstanceProfile, InstanceStatus, LaunchMode, LogEntry, RamBudgetStatus, SnapshotInfo, UiNode,
    ZydraError, ZydraResult,
};
use zydra_ui_fleet::FleetAction;
use zydra_ui_player::PlayerAction;

/// Default periodic telemetry and preview frame refresh cadence.
pub const DEFAULT_TELEMETRY_POLL_INTERVAL: Duration = Duration::from_millis(1_500);

/// Maximum number of active Fleet cards whose live PNG thumbnail is refreshed per tick.
const MAX_FLEET_FRAME_CAPTURES_PER_TICK: usize = 12;

/// Visual severity for `DESIGN.md` Cream toast banners.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Info,
    Error,
}

/// Async events pushed from the Tokio bridge back to all subscribed GPUI windows.
#[derive(Debug, Clone)]
pub enum BridgeEvent {
    FleetSnapshot {
        daemon_status: Option<DaemonStatus>,
        ram_budget: RamBudgetStatus,
        profiles: Vec<InstanceProfile>,
        metrics: Vec<(InstanceId, InstanceMetrics)>,
    },
    InstanceUpdated {
        profile: InstanceProfile,
        metrics: Option<InstanceMetrics>,
    },
    InstanceDeleted {
        id: InstanceId,
    },
    FrameCaptured {
        id: InstanceId,
        png_bytes: Vec<u8>,
    },
    SnapshotsUpdated {
        id: InstanceId,
        snapshots: Vec<SnapshotInfo>,
    },
    UiTreeUpdated {
        id: InstanceId,
        tree: UiNode,
    },
    HooksUpdated {
        id: InstanceId,
        hooks: Vec<HookSpec>,
    },
    LogcatUpdated {
        id: InstanceId,
        entries: Vec<LogEntry>,
    },
    HttpTrafficUpdated {
        id: InstanceId,
        entries: Vec<HttpTrafficEntry>,
    },
    AdbShellOutput {
        id: InstanceId,
        output: String,
    },
    RecordingStateChanged {
        id: InstanceId,
        recording: bool,
    },
    OpenPlayerRequested {
        profile: InstanceProfile,
    },
    Toast {
        kind: ToastKind,
        title: String,
        detail: Option<String>,
    },
}

/// Commands dispatched from GPUI views onto the background Tokio runtime.
#[derive(Debug, Clone)]
pub enum BridgeCommand {
    RefreshAll,
    RefreshPlayerState(InstanceId),
    RefreshLogs(InstanceId),
    RefreshHttp(InstanceId),
    CreateInstanceWithOptions {
        name: String,
        identity: DeviceIdentity,
        auto_start: bool,
        headless: bool,
    },
    Fleet(FleetAction),
    Player(PlayerAction),
}

/// Fan-out event hub supporting the main window plus any number of popped-out player windows
/// with zero event drops.
#[derive(Default)]
struct EventHub {
    subscribers: Mutex<Vec<mpsc::UnboundedSender<BridgeEvent>>>,
    last_frame_hashes: Mutex<HashMap<InstanceId, u64>>,
}

impl EventHub {
    fn subscribe(&self) -> mpsc::UnboundedReceiver<BridgeEvent> {
        let (tx, rx) = mpsc::unbounded_channel();
        if let Ok(mut list) = self.subscribers.lock() {
            list.push(tx);
        }
        // Ensure a newly subscribed window (e.g. Pop-Out Player) receives its initial frame immediately.
        if let Ok(mut map) = self.last_frame_hashes.lock() {
            map.clear();
        }
        rx
    }

    fn emit(&self, event: BridgeEvent) {
        if let BridgeEvent::InstanceDeleted { ref id } = event {
            if let Ok(mut map) = self.last_frame_hashes.lock() {
                map.remove(id);
            }
        }
        if let Ok(mut list) = self.subscribers.lock() {
            list.retain(|tx| tx.send(event.clone()).is_ok());
        }
    }

    /// Emit `FrameCaptured` only when the PNG byte payload changed since the last emitted frame
    /// for `id`, preventing redundant GPUI redraws and texture re-uploads while idle.
    fn emit_frame_if_changed(&self, id: InstanceId, png_bytes: Vec<u8>) {
        let mut hasher = DefaultHasher::new();
        png_bytes.hash(&mut hasher);
        let digest = hasher.finish();
        if let Ok(mut map) = self.last_frame_hashes.lock() {
            if map.get(&id).copied() == Some(digest) {
                return;
            }
            map.insert(id.clone(), digest);
        }
        self.emit(BridgeEvent::FrameCaptured { id, png_bytes });
    }

    fn emit_toast(&self, kind: ToastKind, title: impl Into<String>, detail: Option<String>) {
        self.emit(BridgeEvent::Toast {
            kind,
            title: title.into(),
            detail,
        });
    }

    fn emit_error(&self, context: &str, err: &ZydraError) {
        self.emit_toast(ToastKind::Error, context.to_string(), Some(err.to_string()));
    }
}

/// Multi-thread Tokio bridge managing backend lifecycle, command dispatch, and periodic telemetry.
pub struct ControllerBridge {
    backend: Arc<DesktopBackend>,
    events: Arc<EventHub>,
    cmd_tx: mpsc::UnboundedSender<BridgeCommand>,
    focused_players: Arc<Mutex<HashMap<u64, InstanceId>>>,
    next_window_token: AtomicU64,
    shutdown_tx: watch::Sender<bool>,
    runtime: Mutex<Option<Runtime>>,
}

impl ControllerBridge {
    /// Start the dedicated Tokio runtime, bootstrap `DesktopBackend` (connecting to external
    /// `zydrad` or spawning the embedded `ZydraDaemon`), and launch the command & telemetry tasks.
    pub fn start(
        config: BootstrapConfig,
        poll_interval: Option<Duration>,
    ) -> ZydraResult<Arc<Self>> {
        let runtime = RuntimeBuilder::new_multi_thread()
            .worker_threads(4)
            .thread_name("zydra-desktop-bridge")
            .enable_all()
            .build()
            .map_err(|err| ZydraError::Internal(format!("failed to start Tokio runtime: {err}")))?;

        let backend = Arc::new(runtime.block_on(DesktopBackend::bootstrap(config))?);
        Ok(Self::from_runtime_and_backend(
            runtime,
            backend,
            poll_interval,
        ))
    }

    fn from_runtime_and_backend(
        runtime: Runtime,
        backend: Arc<DesktopBackend>,
        poll_interval: Option<Duration>,
    ) -> Arc<Self> {
        let events = Arc::new(EventHub::default());
        let focused_players: Arc<Mutex<HashMap<u64, InstanceId>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<BridgeCommand>();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        // Background command dispatcher task
        {
            let backend_cmd = Arc::clone(&backend);
            let events_cmd = Arc::clone(&events);
            let mut rx_shutdown = shutdown_rx.clone();
            runtime.spawn(async move {
                loop {
                    tokio::select! {
                        _ = rx_shutdown.changed() => {
                            if *rx_shutdown.borrow() {
                                break;
                            }
                        }
                        maybe_cmd = cmd_rx.recv() => {
                            let Some(cmd) = maybe_cmd else {
                                break;
                            };
                            let b = Arc::clone(&backend_cmd);
                            let e = Arc::clone(&events_cmd);
                            tokio::spawn(async move {
                                execute_command(b, e, cmd).await;
                            });
                        }
                    }
                }
            });
        }

        // Periodic lightweight telemetry & preview frame poller
        if let Some(interval) = poll_interval {
            let backend_poll = Arc::clone(&backend);
            let events_poll = Arc::clone(&events);
            let focused_poll = Arc::clone(&focused_players);
            let mut rx_shutdown = shutdown_rx.clone();
            runtime.spawn(async move {
                let mut ticker = tokio::time::interval(interval);
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    tokio::select! {
                        _ = rx_shutdown.changed() => {
                            if *rx_shutdown.borrow() {
                                break;
                            }
                        }
                        _ = ticker.tick() => {
                            let focused_ids: HashSet<InstanceId> = focused_poll
                                .lock()
                                .map(|m| m.values().cloned().collect())
                                .unwrap_or_default();
                            poll_telemetry_tick(&backend_poll, &events_poll, &focused_ids).await;
                        }
                    }
                }
            });

            // Smooth focused-player frame refresher (450ms cadence ONLY while a player is open
            // so animated Android/Compose transitions like Splash -> Onboarding advance live).
            let backend_focus = Arc::clone(&backend);
            let events_focus = Arc::clone(&events);
            let focused_live = Arc::clone(&focused_players);
            let mut rx_shutdown_focus = shutdown_rx;
            runtime.spawn(async move {
                let frame_interval = interval.min(Duration::from_millis(450));
                let mut ticker = tokio::time::interval(frame_interval);
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    tokio::select! {
                        _ = rx_shutdown_focus.changed() => {
                            if *rx_shutdown_focus.borrow() {
                                break;
                            }
                        }
                        _ = ticker.tick() => {
                            let focused_ids: Vec<InstanceId> = focused_live
                                .lock()
                                .map(|m| m.values().cloned().collect())
                                .unwrap_or_default();
                            for id in focused_ids {
                                if let Ok(profile) = backend_focus.controller.get_instance(id.as_str()).await {
                                    if matches!(profile.status, InstanceStatus::Running) {
                                        capture_and_emit_frame(&backend_focus, &events_focus, &id).await;
                                    }
                                }
                            }
                        }
                    }
                }
            });
        }

        info!(mode = ?backend.mode, "ControllerBridge started");

        Arc::new(Self {
            backend,
            events,
            cmd_tx,
            focused_players,
            next_window_token: AtomicU64::new(1),
            shutdown_tx,
            runtime: Mutex::new(Some(runtime)),
        })
    }

    pub fn backend_mode(&self) -> &BackendMode {
        &self.backend.mode
    }

    /// Subscribe a GPUI window/view to live [`BridgeEvent`] notifications.
    pub fn subscribe(&self) -> mpsc::UnboundedReceiver<BridgeEvent> {
        self.events.subscribe()
    }

    /// Allocate a unique token for tracking which window is viewing which focused player.
    pub fn alloc_window_token(&self) -> u64 {
        self.next_window_token.fetch_add(1, Ordering::Relaxed)
    }

    /// Register or clear the actively displayed `FocusPlayerView` instance for a window token.
    pub fn set_focused_player(&self, window_token: u64, instance_id: Option<InstanceId>) {
        if let Ok(mut map) = self.focused_players.lock() {
            match instance_id {
                Some(id) => {
                    map.insert(window_token, id);
                }
                None => {
                    map.remove(&window_token);
                }
            }
        }
    }

    /// Enqueue any [`BridgeCommand`] onto the background Tokio executor.
    pub fn dispatch(&self, cmd: BridgeCommand) {
        if let Err(err) = self.cmd_tx.send(cmd) {
            warn!(error = %err, "Failed to enqueue BridgeCommand (bridge shutting down)");
        }
    }

    /// Enqueue a [`FleetAction`] from `FleetWorkspaceView`.
    pub fn dispatch_fleet_action(&self, action: FleetAction) {
        self.dispatch(BridgeCommand::Fleet(action));
    }

    /// Enqueue a [`PlayerAction`] from `FocusPlayerView`.
    pub fn dispatch_player_action(&self, action: PlayerAction) {
        self.dispatch(BridgeCommand::Player(action));
    }

    /// Shut down background tasks and embedded daemon servers gracefully.
    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
        self.backend.shutdown();
    }
}

impl Drop for ControllerBridge {
    fn drop(&mut self) {
        self.shutdown();
        if let Ok(mut guard) = self.runtime.lock() {
            if let Some(rt) = guard.take() {
                // `shutdown_background` never panics even if dropped from an async test context.
                rt.shutdown_background();
            }
        }
    }
}

async fn execute_command(
    backend: Arc<DesktopBackend>,
    events: Arc<EventHub>,
    cmd: BridgeCommand,
) {
    match cmd {
        BridgeCommand::RefreshAll => {
            refresh_fleet_snapshot(&backend, &events, true).await;
        }
        BridgeCommand::RefreshPlayerState(id) => {
            refresh_player_state(&backend, &events, &id).await;
        }
        BridgeCommand::RefreshLogs(id) => {
            refresh_logs(&backend, &events, &id).await;
        }
        BridgeCommand::RefreshHttp(id) => {
            refresh_http(&backend, &events, &id).await;
        }
        BridgeCommand::CreateInstanceWithOptions {
            name,
            identity,
            auto_start,
            headless,
        } => {
            handle_create_instance_with_options(
                &backend, &events, name, identity, auto_start, headless,
            )
            .await;
        }
        BridgeCommand::Fleet(action) => {
            handle_fleet_action(&backend, &events, action).await;
        }
        BridgeCommand::Player(action) => {
            handle_player_action(&backend, &events, action).await;
        }
    }
}

async fn handle_create_instance_with_options(
    backend: &DesktopBackend,
    events: &EventHub,
    name: String,
    identity: DeviceIdentity,
    auto_start: bool,
    headless: bool,
) {
    let created = match backend
        .controller
        .create_instance(CreateInstanceParams {
            name,
            identity: Some(identity),
            network: None,
            limits: None,
        })
        .await
    {
        Ok(p) => p,
        Err(err) => {
            events.emit_error("Failed to create instance", &err);
            return;
        }
    };

    sync_local_rootfs_identity(&created);

    let final_profile = if auto_start {
        let launch_mode = if headless {
            LaunchMode::Headless { package: None }
        } else {
            LaunchMode::MiniLauncher
        };
        match backend
            .controller
            .start_instance(StartInstanceParams {
                instance: created.id.to_string(),
                launch_mode,
                force: false,
            })
            .await
        {
            Ok(started) => started,
            Err(err) => {
                events.emit_toast(
                    ToastKind::Error,
                    format!("Created '{}', but failed to boot", created.name),
                    Some(err.to_string()),
                );
                created
            }
        }
    } else {
        created
    };

    let metrics = backend
        .controller
        .instance_metrics(final_profile.id.as_str())
        .await
        .ok();
    events.emit(BridgeEvent::InstanceUpdated {
        profile: final_profile.clone(),
        metrics,
    });
    if matches!(final_profile.status, InstanceStatus::Running) {
        capture_and_emit_frame(backend, events, &final_profile.id).await;
    }

    let status_note = match final_profile.status {
        InstanceStatus::Running => format!(
            "Booted {} ({}) on adb :{}",
            final_profile.identity.model,
            final_profile.id,
            final_profile.adb_port.unwrap_or(5555)
        ),
        InstanceStatus::Headless => format!(
            "Booted headless {} ({})",
            final_profile.identity.model, final_profile.id
        ),
        _ => format!("Ready ({})", final_profile.identity.model),
    };
    events.emit_toast(
        ToastKind::Success,
        format!("Created '{}'", final_profile.name),
        Some(status_note),
    );
    refresh_fleet_snapshot(backend, events, false).await;
}

async fn handle_fleet_action(
    backend: &DesktopBackend,
    events: &EventHub,
    action: FleetAction,
) {
    match action {
        FleetAction::CreateInstance { name } => {
            let resolved_name = match name {
                Some(explicit) => explicit,
                None => next_unique_default_name(backend, "Pixel 8").await,
            };
            let identity = DevicePreset::Pixel8.build_identity();
            handle_create_instance_with_options(
                backend,
                events,
                resolved_name,
                identity,
                true,
                false,
            )
            .await;
        }
        FleetAction::OpenPlayer(id) => match backend.controller.get_instance(id.as_str()).await {
            Ok(profile) => {
                events.emit(BridgeEvent::OpenPlayerRequested { profile });
                refresh_player_state(backend, events, &id).await;
            }
            Err(err) => events.emit_error("Cannot open player", &err),
        },
        FleetAction::StartInstance { id, headless } => {
            let launch_mode = if headless {
                LaunchMode::Headless { package: None }
            } else {
                LaunchMode::MiniLauncher
            };
            match backend
                .controller
                .start_instance(StartInstanceParams {
                    instance: id.to_string(),
                    launch_mode,
                    force: false,
                })
                .await
            {
                Ok(profile) => {
                    let metrics = backend
                        .controller
                        .instance_metrics(profile.id.as_str())
                        .await
                        .ok();
                    events.emit(BridgeEvent::InstanceUpdated {
                        profile: profile.clone(),
                        metrics,
                    });
                    if matches!(profile.status, InstanceStatus::Running) {
                        capture_and_emit_frame(backend, events, &profile.id).await;
                    }
                    events.emit_toast(
                        ToastKind::Success,
                        format!("Started '{}'", profile.name),
                        profile.adb_port.map(|p| format!("ADB listening on 127.0.0.1:{p}")),
                    );
                    refresh_fleet_snapshot(backend, events, false).await;
                }
                Err(err) => events.emit_error("Failed to start instance", &err),
            }
        }
        FleetAction::StopInstance(id) => {
            match backend.controller.stop_instance(id.as_str()).await {
                Ok(()) => {
                    if let Ok(profile) = backend.controller.get_instance(id.as_str()).await {
                        events.emit(BridgeEvent::InstanceUpdated {
                            profile: profile.clone(),
                            metrics: Some(InstanceMetrics::default()),
                        });
                        events.emit_toast(
                            ToastKind::Info,
                            format!("Stopped '{}'", profile.name),
                            None,
                        );
                    }
                    refresh_fleet_snapshot(backend, events, false).await;
                }
                Err(err) => events.emit_error("Failed to stop instance", &err),
            }
        }
        FleetAction::ToggleHeadless { id, headless } => {
            toggle_headless_mode(backend, events, &id, headless).await;
        }
        FleetAction::CloneInstance { id, new_name } => {
            match backend
                .controller
                .clone_instance(CloneInstanceParams {
                    source: id.to_string(),
                    new_name,
                })
                .await
            {
                Ok(cloned) => {
                    sync_local_rootfs_identity(&cloned);
                    events.emit(BridgeEvent::InstanceUpdated {
                        profile: cloned.clone(),
                        metrics: Some(InstanceMetrics::default()),
                    });
                    events.emit_toast(
                        ToastKind::Success,
                        format!("Cloned '{}'", cloned.name),
                        Some("APFS Copy-on-Write rootfs ready".to_string()),
                    );
                    refresh_fleet_snapshot(backend, events, false).await;
                }
                Err(err) => events.emit_error("Failed to clone instance", &err),
            }
        }
        FleetAction::DeleteInstance(id) => {
            match backend.controller.delete_instance(id.as_str()).await {
                Ok(()) => {
                    events.emit(BridgeEvent::InstanceDeleted { id: id.clone() });
                    events.emit_toast(
                        ToastKind::Info,
                        format!("Deleted instance {}", id.as_str()),
                        None,
                    );
                    refresh_fleet_snapshot(backend, events, false).await;
                }
                Err(err) => events.emit_error("Failed to delete instance", &err),
            }
        }
        FleetAction::BatchStart(ids) => {
            if ids.is_empty() {
                events.emit_toast(ToastKind::Info, "No instances selected to start", None);
                return;
            }
            let mut started = 0usize;
            let mut errors = Vec::new();
            for id in ids {
                match backend
                    .controller
                    .start_instance(StartInstanceParams {
                        instance: id.to_string(),
                        launch_mode: LaunchMode::MiniLauncher,
                        force: false,
                    })
                    .await
                {
                    Ok(_) => started += 1,
                    Err(err) => errors.push(format!("{}: {}", id, err)),
                }
            }
            if errors.is_empty() {
                events.emit_toast(
                    ToastKind::Success,
                    format!("Started {started} instance(s)"),
                    None,
                );
            } else {
                events.emit_toast(
                    ToastKind::Error,
                    format!("Started {started}, {} failed", errors.len()),
                    Some(errors.join(" · ")),
                );
            }
            refresh_fleet_snapshot(backend, events, true).await;
        }
        FleetAction::BatchStop(ids) => {
            if ids.is_empty() {
                events.emit_toast(ToastKind::Info, "No instances selected to stop", None);
                return;
            }
            let mut stopped = 0usize;
            let mut errors = Vec::new();
            for id in ids {
                match backend.controller.stop_instance(id.as_str()).await {
                    Ok(()) => stopped += 1,
                    Err(err) => errors.push(format!("{}: {}", id, err)),
                }
            }
            if errors.is_empty() {
                events.emit_toast(
                    ToastKind::Info,
                    format!("Stopped {stopped} instance(s)"),
                    None,
                );
            } else {
                events.emit_toast(
                    ToastKind::Error,
                    format!("Stopped {stopped}, {} failed", errors.len()),
                    Some(errors.join(" · ")),
                );
            }
            refresh_fleet_snapshot(backend, events, false).await;
        }
        FleetAction::BatchClone(ids) => {
            if ids.is_empty() {
                events.emit_toast(ToastKind::Info, "No instances selected to clone", None);
                return;
            }
            let mut cloned_count = 0usize;
            let mut errors = Vec::new();
            for id in ids {
                let base_name = backend
                    .controller
                    .get_instance(id.as_str())
                    .await
                    .map(|p| format!("{} Copy", p.name))
                    .unwrap_or_else(|_| format!("{} Copy", id.as_str()));
                let unique_name = next_unique_default_name(backend, &base_name).await;
                match backend
                    .controller
                    .clone_instance(CloneInstanceParams {
                        source: id.to_string(),
                        new_name: unique_name,
                    })
                    .await
                {
                    Ok(cloned) => {
                        sync_local_rootfs_identity(&cloned);
                        cloned_count += 1;
                    }
                    Err(err) => errors.push(format!("{}: {}", id, err)),
                }
            }
            if errors.is_empty() {
                events.emit_toast(
                    ToastKind::Success,
                    format!("Cloned {cloned_count} instance(s) via APFS CoW"),
                    None,
                );
            } else {
                events.emit_toast(
                    ToastKind::Error,
                    format!("Cloned {cloned_count}, {} failed", errors.len()),
                    Some(errors.join(" · ")),
                );
            }
            refresh_fleet_snapshot(backend, events, false).await;
        }
        FleetAction::BatchToggleHeadless(ids) => {
            if ids.is_empty() {
                events.emit_toast(
                    ToastKind::Info,
                    "No instances selected to toggle headless",
                    None,
                );
                return;
            }
            let mut toggled = 0usize;
            for id in ids {
                if let Ok(profile) = backend.controller.get_instance(id.as_str()).await {
                    let target_headless = !matches!(profile.status, InstanceStatus::Headless);
                    if toggle_headless_quiet(backend, &id, target_headless)
                        .await
                        .is_ok()
                    {
                        toggled += 1;
                    }
                }
            }
            events.emit_toast(
                ToastKind::Info,
                format!("Toggled headless mode on {toggled} instance(s)"),
                None,
            );
            refresh_fleet_snapshot(backend, events, true).await;
        }
        FleetAction::InstallApk {
            target_instance,
            paths,
        } => {
            install_apks(backend, events, target_instance, paths).await;
        }
        FleetAction::OpenInstallApkDialog => {
            // Handled directly by GPUI shell using native macOS `cx.prompt_for_paths`.
        }
        FleetAction::LaunchPackage {
            instance_id,
            package_name,
        } => {
            let profile = match backend.controller.get_instance(instance_id.as_str()).await {
                Ok(p) => p,
                Err(err) => {
                    events.emit_error("Cannot launch package", &err);
                    return;
                }
            };
            let res = if matches!(
                profile.status,
                InstanceStatus::Running | InstanceStatus::Headless
            ) {
                backend
                    .controller
                    .launch_package(instance_id.as_str(), &package_name, None)
                    .await
                    .map(|()| profile)
            } else {
                backend
                    .controller
                    .start_instance(StartInstanceParams {
                        instance: instance_id.to_string(),
                        launch_mode: LaunchMode::DirectApk {
                            package: package_name.clone(),
                            activity: None,
                        },
                        force: false,
                    })
                    .await
            };
            match res {
                Ok(updated) => {
                    events.emit(BridgeEvent::OpenPlayerRequested {
                        profile: updated.clone(),
                    });
                    events.emit_toast(
                        ToastKind::Success,
                        format!("Launched {package_name}"),
                        Some(format!("Running on '{}'", updated.name)),
                    );
                    refresh_fleet_snapshot(backend, events, false).await;
                    refresh_player_state(backend, events, &instance_id).await;
                }
                Err(err) => events.emit_error("Failed to launch package", &err),
            }
        }
        FleetAction::UninstallPackage {
            instance_id,
            package_name,
        } => {
            match backend
                .controller
                .uninstall_package(instance_id.as_str(), &package_name)
                .await
            {
                Ok(()) => {
                    events.emit_toast(
                        ToastKind::Info,
                        format!("Uninstalled {package_name}"),
                        None,
                    );
                    refresh_fleet_snapshot(backend, events, false).await;
                }
                Err(err) => events.emit_error("Failed to uninstall package", &err),
            }
        }
        FleetAction::CopySnippet { label, .. } => {
            events.emit_toast(
                ToastKind::Info,
                format!("Copied {label} snippet to clipboard"),
                None,
            );
        }
        FleetAction::Refresh => {
            refresh_fleet_snapshot(backend, events, true).await;
        }
    }
}

async fn handle_player_action(
    backend: &DesktopBackend,
    events: &EventHub,
    action: PlayerAction,
) {
    match action {
        PlayerAction::BackToFleet | PlayerAction::PopOutWindow(_) => {
            // Navigation & window management handled by GPUI shell / pop-out window.
        }
        PlayerAction::ToggleHeadless { id, headless } => {
            toggle_headless_mode(backend, events, &id, headless).await;
        }
        PlayerAction::CaptureScreenshot(id) => {
            match backend.controller.capture_screen(id.as_str()).await {
                Ok(cap) => match base64::engine::general_purpose::STANDARD.decode(&cap.png_base64) {
                    Ok(png_bytes) => {
                        let saved_note = save_screenshot_png(&backend.home_dir, &id, &png_bytes)
                            .map(|p| format!("{}×{} saved to {}", cap.width, cap.height, p.display()))
                            .unwrap_or_else(|_| format!("{}×{} PNG captured", cap.width, cap.height));
                        events.emit(BridgeEvent::FrameCaptured {
                            id: id.clone(),
                            png_bytes,
                        });
                        events.emit_toast(
                            ToastKind::Success,
                            "Screenshot captured",
                            Some(saved_note),
                        );
                    }
                    Err(err) => {
                        events.emit_toast(
                            ToastKind::Error,
                            "Screenshot decode failed",
                            Some(err.to_string()),
                        );
                    }
                },
                Err(err) => events.emit_error("Screenshot failed", &err),
            }
        }
        PlayerAction::ToggleRecording { id, start } => {
            if start {
                let rec_dir = backend.home_dir.join("recordings");
                if let Err(err) = std::fs::create_dir_all(&rec_dir) {
                    events.emit_toast(
                        ToastKind::Error,
                        "Cannot create recordings directory",
                        Some(err.to_string()),
                    );
                    events.emit(BridgeEvent::RecordingStateChanged {
                        id,
                        recording: false,
                    });
                    return;
                }
                let output_path =
                    rec_dir.join(format!("{}-{}.mp4", id.as_str(), unix_timestamp_ms()));
                match backend.media.start_recording(id.as_str(), &output_path).await {
                    Ok(()) => {
                        events.emit(BridgeEvent::RecordingStateChanged {
                            id,
                            recording: true,
                        });
                        events.emit_toast(
                            ToastKind::Info,
                            "Recording started",
                            Some(output_path.display().to_string()),
                        );
                    }
                    Err(err) => {
                        events.emit(BridgeEvent::RecordingStateChanged {
                            id,
                            recording: false,
                        });
                        events.emit_error("Failed to start recording", &err);
                    }
                }
            } else {
                match backend.media.stop_recording(id.as_str()).await {
                    Ok(path) => {
                        events.emit(BridgeEvent::RecordingStateChanged {
                            id,
                            recording: false,
                        });
                        events.emit_toast(
                            ToastKind::Success,
                            "Recording saved",
                            Some(path.display().to_string()),
                        );
                    }
                    Err(err) => {
                        events.emit(BridgeEvent::RecordingStateChanged {
                            id,
                            recording: false,
                        });
                        events.emit_error("Failed to stop recording", &err);
                    }
                }
            }
        }
        PlayerAction::Rotate { id, degrees } => {
            let deg = degrees % 360;
            if let Ok(profile) = backend.controller.get_instance(id.as_str()).await {
                let mut sensors = profile.sensors;
                sensors.orientation_deg = deg;
                if let Err(err) = backend.controller.set_sensors(id.as_str(), sensors).await {
                    events.emit_error("Failed to update orientation", &err);
                    return;
                }
                if matches!(
                    profile.status,
                    InstanceStatus::Running | InstanceStatus::Headless
                ) {
                    let _ = backend
                        .controller
                        .send_input(id.as_str(), InputEvent::Rotate { degrees: deg })
                        .await;
                    capture_and_emit_frame(backend, events, &id).await;
                }
                refresh_single_profile(backend, events, &id).await;
            }
        }
        PlayerAction::SendInput { id, event } => {
            let should_refresh = !matches!(
                event,
                InputEvent::TouchDown { .. } | InputEvent::TouchMove { .. }
            );
            match backend.controller.send_input(id.as_str(), event).await {
                Ok(()) => {
                    if should_refresh {
                        capture_and_emit_frame(backend, events, &id).await;
                        refresh_logs(backend, events, &id).await;
                    }
                }
                Err(err) => {
                    if should_refresh {
                        events.emit_error("Input dispatch failed", &err);
                    }
                }
            }
        }
        PlayerAction::InstallApk { id, paths } => {
            install_apks(backend, events, Some(id), paths).await;
        }
        PlayerAction::UpdateNetwork { id, profile } => {
            match backend.controller.set_network(id.as_str(), profile).await {
                Ok(()) => {
                    refresh_single_profile(backend, events, &id).await;
                    refresh_http(backend, events, &id).await;
                }
                Err(err) => events.emit_error("Network update failed", &err),
            }
        }
        PlayerAction::UpdateGps { id, gps } => {
            match backend.controller.set_gps(id.as_str(), gps).await {
                Ok(()) => {
                    refresh_single_profile(backend, events, &id).await;
                    refresh_logs(backend, events, &id).await;
                }
                Err(err) => events.emit_error("GPS update failed", &err),
            }
        }
        PlayerAction::UpdateSensors { id, sensors } => {
            match backend.controller.set_sensors(id.as_str(), sensors).await {
                Ok(()) => {
                    refresh_single_profile(backend, events, &id).await;
                }
                Err(err) => events.emit_error("Sensor update failed", &err),
            }
        }
        PlayerAction::UpdateIdentity { id, identity } => {
            match backend.controller.set_identity(id.as_str(), identity).await {
                Ok(()) => {
                    if let Ok(updated) = backend.controller.get_instance(id.as_str()).await {
                        sync_local_rootfs_identity(&updated);
                        events.emit(BridgeEvent::InstanceUpdated {
                            profile: updated.clone(),
                            metrics: None,
                        });
                        events.emit_toast(
                            ToastKind::Success,
                            "Device identity updated",
                            Some(format!(
                                "{} · {}",
                                updated.identity.model, updated.identity.android_id
                            )),
                        );
                    }
                    refresh_fleet_snapshot(backend, events, false).await;
                }
                Err(err) => events.emit_error("Identity update failed", &err),
            }
        }
        PlayerAction::CreateSnapshot { id, name } => {
            match backend.controller.create_snapshot(id.as_str(), &name).await {
                Ok(snap) => {
                    let mode_label = if snap.apfs_cow { "APFS CoW" } else { "Copy" };
                    events.emit_toast(
                        ToastKind::Success,
                        format!("Snapshot '{}' created", snap.name),
                        Some(format!("{} · {} ({} KB)", snap.id, mode_label, snap.size_bytes / 1024)),
                    );
                    if let Ok(snaps) = backend.controller.list_snapshots(id.as_str()).await {
                        events.emit(BridgeEvent::SnapshotsUpdated {
                            id,
                            snapshots: snaps,
                        });
                    }
                }
                Err(err) => events.emit_error("Snapshot creation failed", &err),
            }
        }
        PlayerAction::RestoreSnapshot { id, snapshot_id } => {
            match backend
                .controller
                .restore_snapshot(id.as_str(), &snapshot_id)
                .await
            {
                Ok(()) => {
                    events.emit_toast(
                        ToastKind::Success,
                        format!("Restored snapshot {snapshot_id}"),
                        None,
                    );
                    refresh_single_profile(backend, events, &id).await;
                }
                Err(err) => events.emit_error("Snapshot restore failed", &err),
            }
        }
        PlayerAction::DeleteSnapshot { id, snapshot_id } => {
            match backend
                .controller
                .delete_snapshot(id.as_str(), &snapshot_id)
                .await
            {
                Ok(()) => {
                    events.emit_toast(
                        ToastKind::Info,
                        format!("Deleted snapshot {snapshot_id}"),
                        None,
                    );
                    if let Ok(snaps) = backend.controller.list_snapshots(id.as_str()).await {
                        events.emit(BridgeEvent::SnapshotsUpdated {
                            id,
                            snapshots: snaps,
                        });
                    }
                }
                Err(err) => events.emit_error("Snapshot delete failed", &err),
            }
        }
        PlayerAction::RefreshUiTree(id) => match backend.controller.dump_ui_tree(id.as_str()).await {
            Ok(tree) => {
                events.emit(BridgeEvent::UiTreeUpdated { id, tree });
            }
            Err(err) => events.emit_error("UI hierarchy dump failed", &err),
        },
        PlayerAction::TapUiNode { id, x, y } => {
            match backend
                .controller
                .send_input(id.as_str(), InputEvent::Tap { x, y })
                .await
            {
                Ok(()) => {
                    capture_and_emit_frame(backend, events, &id).await;
                    if let Ok(tree) = backend.controller.dump_ui_tree(id.as_str()).await {
                        events.emit(BridgeEvent::UiTreeUpdated {
                            id: id.clone(),
                            tree,
                        });
                    }
                    refresh_logs(backend, events, &id).await;
                }
                Err(err) => events.emit_error("Tap UI node failed", &err),
            }
        }
        PlayerAction::AddHook { id, hook } => {
            let label = format!("{}::{}", hook.class_name, hook.method_name);
            match backend.controller.add_hook(id.as_str(), hook).await {
                Ok(()) => {
                    if let Ok(hooks) = backend.controller.list_hooks(id.as_str()).await {
                        events.emit(BridgeEvent::HooksUpdated {
                            id: id.clone(),
                            hooks,
                        });
                    }
                    refresh_logs(backend, events, &id).await;
                    events.emit_toast(ToastKind::Success, "Hook installed", Some(label));
                }
                Err(err) => events.emit_error("Failed to install hook", &err),
            }
        }
        PlayerAction::RemoveHook { id, hook_id } => {
            match backend
                .controller
                .remove_hook(id.as_str(), &hook_id)
                .await
            {
                Ok(()) => {
                    if let Ok(hooks) = backend.controller.list_hooks(id.as_str()).await {
                        events.emit(BridgeEvent::HooksUpdated { id, hooks });
                    }
                    events.emit_toast(
                        ToastKind::Info,
                        format!("Removed hook {hook_id}"),
                        None,
                    );
                }
                Err(err) => events.emit_error("Failed to remove hook", &err),
            }
        }
        PlayerAction::ToggleHook {
            id,
            hook_id,
            enabled,
        } => {
            if let Ok(hooks) = backend.controller.list_hooks(id.as_str()).await {
                if let Some(mut found) = hooks.into_iter().find(|h| h.id == hook_id) {
                    found.enabled = enabled;
                    match backend.controller.add_hook(id.as_str(), found).await {
                        Ok(()) => {
                            if let Ok(updated) = backend.controller.list_hooks(id.as_str()).await {
                                events.emit(BridgeEvent::HooksUpdated { id, hooks: updated });
                            }
                        }
                        Err(err) => events.emit_error("Failed to toggle hook", &err),
                    }
                }
            }
        }
        PlayerAction::SetPrivileged { id, enabled } => {
            match backend
                .controller
                .set_privileged(id.as_str(), enabled)
                .await
            {
                Ok(()) => {
                    refresh_single_profile(backend, events, &id).await;
                    events.emit_toast(
                        ToastKind::Info,
                        if enabled {
                            "Virtual su root enabled"
                        } else {
                            "Virtual su root disabled"
                        },
                        None,
                    );
                }
                Err(err) => events.emit_error("Failed to toggle privileged mode", &err),
            }
        }
        PlayerAction::RunAdbShell { id, command } => {
            let profile = match backend.controller.get_instance(id.as_str()).await {
                Ok(p) => p,
                Err(err) => {
                    events.emit(BridgeEvent::AdbShellOutput {
                        id,
                        output: format!("error: {err}"),
                    });
                    return;
                }
            };
            match execute_shell_command(
                &backend.controller,
                &backend.adb_state,
                &profile,
                &command,
            )
            .await
            {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    let display = if text.trim().is_empty() {
                        "(ok)".to_string()
                    } else {
                        text
                    };
                    events.emit(BridgeEvent::AdbShellOutput {
                        id: id.clone(),
                        output: display,
                    });
                    refresh_logs(backend, events, &id).await;
                    if command.starts_with("pm ") || command.starts_with("am ") {
                        refresh_fleet_snapshot(backend, events, false).await;
                    }
                }
                Err(err) => {
                    events.emit(BridgeEvent::AdbShellOutput {
                        id,
                        output: format!("error: {err}"),
                    });
                }
            }
        }
        PlayerAction::ClearLogcat(_) | PlayerAction::ClearHttpTraffic(_) => {
            // Local terminal buffer cleared by view watermark.
        }
    }
}

async fn toggle_headless_mode(
    backend: &DesktopBackend,
    events: &EventHub,
    id: &InstanceId,
    headless: bool,
) {
    match toggle_headless_quiet(backend, id, headless).await {
        Ok(updated) => {
            let metrics = backend
                .controller
                .instance_metrics(updated.id.as_str())
                .await
                .ok();
            events.emit(BridgeEvent::InstanceUpdated {
                profile: updated.clone(),
                metrics,
            });
            if matches!(updated.status, InstanceStatus::Running) {
                capture_and_emit_frame(backend, events, &updated.id).await;
            }
            events.emit_toast(
                ToastKind::Info,
                if headless {
                    format!("Switched '{}' to Headless", updated.name)
                } else {
                    format!("Attached UI to '{}'", updated.name)
                },
                None,
            );
            refresh_fleet_snapshot(backend, events, false).await;
        }
        Err(err) => events.emit_error("Failed to toggle headless mode", &err),
    }
}

async fn toggle_headless_quiet(
    backend: &DesktopBackend,
    id: &InstanceId,
    headless: bool,
) -> ZydraResult<InstanceProfile> {
    let current = backend.controller.get_instance(id.as_str()).await?;
    let currently_active = matches!(
        current.status,
        InstanceStatus::Running | InstanceStatus::Headless
    );
    let currently_headless = matches!(current.status, InstanceStatus::Headless);

    if currently_active && currently_headless == headless {
        return Ok(current);
    }

    if currently_active {
        backend.controller.stop_instance(id.as_str()).await?;
    }

    let launch_mode = if headless {
        LaunchMode::Headless { package: None }
    } else {
        LaunchMode::MiniLauncher
    };
    backend
        .controller
        .start_instance(StartInstanceParams {
            instance: id.to_string(),
            launch_mode,
            force: false,
        })
        .await
}

async fn install_apks(
    backend: &DesktopBackend,
    events: &EventHub,
    target_instance: Option<InstanceId>,
    paths: Vec<PathBuf>,
) {
    if paths.is_empty() {
        return;
    }

    let target_id = match target_instance {
        Some(id) => id,
        None => match backend.controller.list_instances().await {
            Ok(list) => {
                if let Some(active) = list.iter().find(|p| {
                    matches!(
                        p.status,
                        InstanceStatus::Running | InstanceStatus::Headless
                    )
                }) {
                    active.id.clone()
                } else if let Some(first) = list.first() {
                    first.id.clone()
                } else {
                    events.emit_toast(
                        ToastKind::Error,
                        "No instances available for APK install",
                        Some("Create an instance first with + New Instance".to_string()),
                    );
                    return;
                }
            }
            Err(err) => {
                events.emit_error("Failed to list instances", &err);
                return;
            }
        },
    };

    let mut installed_names = Vec::new();
    let mut errors = Vec::new();
    for path in paths {
        match backend
            .controller
            .install_package(InstallPackageParams {
                instance: target_id.to_string(),
                apk_path: path.clone(),
                grant_permissions: true,
            })
            .await
        {
            Ok(pkg) => installed_names.push(format!("{} ({})", pkg.label, pkg.package_name)),
            Err(err) => {
                let fname = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("package");
                errors.push(format!("{fname}: {err}"));
            }
        }
    }

    if !installed_names.is_empty() {
        events.emit_toast(
            ToastKind::Success,
            format!("Installed {} package(s)", installed_names.len()),
            Some(installed_names.join(", ")),
        );
    }
    if !errors.is_empty() {
        events.emit_toast(
            ToastKind::Error,
            "APK installation error",
            Some(errors.join(" · ")),
        );
    }

    refresh_single_profile(backend, events, &target_id).await;
    refresh_fleet_snapshot(backend, events, false).await;
}

async fn poll_telemetry_tick(
    backend: &DesktopBackend,
    events: &EventHub,
    focused_ids: &HashSet<InstanceId>,
) {
    let profiles = match backend.controller.list_instances().await {
        Ok(p) => p,
        Err(err) => {
            debug!(error = %err, "Telemetry poll list_instances failed");
            return;
        }
    };
    let daemon_status = backend.controller.daemon_status().await.ok();
    let ram_budget = match &daemon_status {
        Some(ds) => ds.ram_budget.clone(),
        None => match backend.controller.ram_budget().await {
            Ok(rb) => rb,
            Err(_) => return,
        },
    };

    let mut metrics_pairs = Vec::new();
    let mut frame_captures = 0usize;

    for profile in &profiles {
        let is_active = matches!(
            profile.status,
            InstanceStatus::Running | InstanceStatus::Headless | InstanceStatus::Starting
        );
        let is_focused = focused_ids.contains(&profile.id);

        if is_active || is_focused {
            if let Ok(m) = backend.controller.instance_metrics(profile.id.as_str()).await {
                metrics_pairs.push((profile.id.clone(), m));
            }
        }

        // Capture lightweight PNG preview frames for active visible instances & focused players.
        let wants_frame = matches!(profile.status, InstanceStatus::Running)
            && (is_focused || frame_captures < MAX_FLEET_FRAME_CAPTURES_PER_TICK);
        if wants_frame {
            capture_and_emit_frame(backend, events, &profile.id).await;
            frame_captures += 1;
        }

        if is_focused && is_active {
            refresh_logs(backend, events, &profile.id).await;
            refresh_http(backend, events, &profile.id).await;
        }
    }

    events.emit(BridgeEvent::FleetSnapshot {
        daemon_status,
        ram_budget,
        profiles,
        metrics: metrics_pairs,
    });
}

async fn refresh_fleet_snapshot(
    backend: &DesktopBackend,
    events: &EventHub,
    capture_frames: bool,
) {
    let profiles = match backend.controller.list_instances().await {
        Ok(list) => list,
        Err(err) => {
            events.emit_error("Failed to refresh fleet", &err);
            return;
        }
    };
    let daemon_status = backend.controller.daemon_status().await.ok();
    let ram_budget = match &daemon_status {
        Some(ds) => ds.ram_budget.clone(),
        None => match backend.controller.ram_budget().await {
            Ok(rb) => rb,
            Err(err) => {
                events.emit_error("Failed to read RAM budget", &err);
                return;
            }
        },
    };

    let mut metrics_pairs = Vec::new();
    for profile in &profiles {
        if matches!(
            profile.status,
            InstanceStatus::Running | InstanceStatus::Headless | InstanceStatus::Starting
        ) {
            if let Ok(m) = backend.controller.instance_metrics(profile.id.as_str()).await {
                metrics_pairs.push((profile.id.clone(), m));
            }
        }
    }

    events.emit(BridgeEvent::FleetSnapshot {
        daemon_status,
        ram_budget,
        profiles: profiles.clone(),
        metrics: metrics_pairs,
    });

    if capture_frames {
        for profile in profiles
            .iter()
            .filter(|p| matches!(p.status, InstanceStatus::Running))
            .take(MAX_FLEET_FRAME_CAPTURES_PER_TICK)
        {
            capture_and_emit_frame(backend, events, &profile.id).await;
        }
    }
}

async fn refresh_single_profile(backend: &DesktopBackend, events: &EventHub, id: &InstanceId) {
    if let Ok(profile) = backend.controller.get_instance(id.as_str()).await {
        let metrics = backend.controller.instance_metrics(id.as_str()).await.ok();
        events.emit(BridgeEvent::InstanceUpdated { profile, metrics });
    }
}

async fn refresh_player_state(backend: &DesktopBackend, events: &EventHub, id: &InstanceId) {
    let Ok(profile) = backend.controller.get_instance(id.as_str()).await else {
        return;
    };
    let is_active = matches!(
        profile.status,
        InstanceStatus::Running | InstanceStatus::Headless
    );
    let metrics = backend.controller.instance_metrics(id.as_str()).await.ok();
    events.emit(BridgeEvent::InstanceUpdated {
        profile: profile.clone(),
        metrics,
    });

    if let Ok(snaps) = backend.controller.list_snapshots(id.as_str()).await {
        events.emit(BridgeEvent::SnapshotsUpdated {
            id: id.clone(),
            snapshots: snaps,
        });
    }
    if let Ok(hooks) = backend.controller.list_hooks(id.as_str()).await {
        events.emit(BridgeEvent::HooksUpdated {
            id: id.clone(),
            hooks,
        });
    }

    if is_active {
        if matches!(profile.status, InstanceStatus::Running) {
            capture_and_emit_frame(backend, events, id).await;
        }
        if let Ok(tree) = backend.controller.dump_ui_tree(id.as_str()).await {
            events.emit(BridgeEvent::UiTreeUpdated {
                id: id.clone(),
                tree,
            });
        }
    }
}

async fn refresh_logs(backend: &DesktopBackend, events: &EventHub, id: &InstanceId) {
    if let Ok(entries) = backend.controller.logcat(id.as_str(), 200).await {
        events.emit(BridgeEvent::LogcatUpdated {
            id: id.clone(),
            entries,
        });
    }
}

async fn refresh_http(backend: &DesktopBackend, events: &EventHub, id: &InstanceId) {
    if let Ok(entries) = backend.controller.http_traffic(id.as_str(), 100).await {
        events.emit(BridgeEvent::HttpTrafficUpdated {
            id: id.clone(),
            entries,
        });
    }
}

async fn capture_and_emit_frame(backend: &DesktopBackend, events: &EventHub, id: &InstanceId) {
    if let Ok(cap) = backend.controller.capture_screen(id.as_str()).await {
        if let Ok(png_bytes) = base64::engine::general_purpose::STANDARD.decode(&cap.png_base64) {
            events.emit_frame_if_changed(id.clone(), png_bytes);
        }
    }
}

async fn next_unique_default_name(backend: &DesktopBackend, prefix: &str) -> String {
    let existing: HashSet<String> = backend
        .controller
        .list_instances()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.name.to_ascii_lowercase())
        .collect();

    if !existing.contains(&prefix.to_ascii_lowercase()) {
        return prefix.to_string();
    }
    for n in 2..10_000 {
        let candidate = format!("{prefix} {n}");
        if !existing.contains(&candidate.to_ascii_lowercase()) {
            return candidate;
        }
    }
    format!("{prefix}-{}", unix_timestamp_ms())
}

fn save_screenshot_png(
    home_dir: &std::path::Path,
    id: &InstanceId,
    png_bytes: &[u8],
) -> std::io::Result<PathBuf> {
    let dir = home_dir.join("screenshots");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}-{}.png", id.as_str(), unix_timestamp_ms()));
    std::fs::write(&path, png_bytes)?;
    Ok(path)
}

fn unix_timestamp_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}
