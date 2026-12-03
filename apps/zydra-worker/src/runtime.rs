//! Per-instance Android 14 worker runtime integrating Lanes A–F and handling `WorkerCommand`s.

use crate::bridge::{
    now_timestamp_ms, register_vm_bridges, verify_dex_bytes, BionicSymbolResolver, NativeShims,
};
use crate::inflater::CachedApkVisuals;
use crate::jvm_host::{JvmAppSession, JvmHostEnvironment, JvmLaunchSpec};
use crate::ui::{build_activity_view_tree, build_inflated_activity_view_tree, ActivityViewParams};
use base64::Engine as _;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tracing::{debug, info, warn};
use zydra_abi::{
    DexEngine, DexValue, ElfLoader, NetworkRouter, RenderBackend, VirtualFs,
};
use zydra_apk::ApkBundle;
use zydra_bionic::{BionicRuntime, LogRingBuffer};
use zydra_device::DeviceSimulator;
use zydra_dex::DexFile;
use zydra_elf::Arm64ElfLoader;
use zydra_fw_core::{
    FrameworkCore, LaunchBootstrapResult, MINI_LAUNCHER_ACTIVITY, MINI_LAUNCHER_PACKAGE,
};
use zydra_fw_gms::GmsServices;
use zydra_fw_ui::{DecodedBitmap, UiAction, ViewTree};
use zydra_fw_web::{WebViewConfig, WebViewManager};
use zydra_interp::{MethodKey, RustDexVm};
use zydra_jdwp::state::DebugSessionState;
use zydra_jdwp::{JdwpServer, JdwpServerHandle};
use zydra_jit::CraneliftJitEngine;
use zydra_media::ZydraMediaController;
use zydra_net::InstanceNetworkRouter;
use zydra_proto::{SurfaceDescriptor, WorkerCommand, WorkerEvent};
use zydra_render_2d::{PureRustRenderer, RenderConfig};
use zydra_render_gles::GlesContext;
use zydra_sandbox::{current_process_max_rss_bytes, process_rss_bytes};
use zydra_types::{
    DeviceIdentity, GpsPoint, HookKind, HookSpec, HttpTrafficEntry, InputEvent, InstalledPackage,
    InstanceMetrics, InstanceProfile, LaunchMode, LogEntry, LogLevel, NetworkProfile, SensorState,
    ZydraError, ZydraResult,
};
use zydra_vfs::JailedVirtualFs;

/// Reserved hook ID used when `NetworkProfile::ssl_pinning_bypass` is toggled on/off.
pub const AUTO_SSL_BYPASS_HOOK_ID: &str = "__zydra_auto_ssl_pinning_bypass";

/// Configuration used to bootstrap a [`WorkerRuntime`].
#[derive(Debug, Clone)]
pub struct WorkerRuntimeConfig {
    pub profile: InstanceProfile,
    pub headless: bool,
    pub jdwp_port: Option<u16>,
    pub use_in_memory_clipboard: bool,
    /// Prefer Metal/Vello GPU path over `tiny-skia` + `cosmic-text` software rendering.
    /// Defaults to `false` so real macOS anti-aliased system fonts & Unicode render cleanly.
    pub prefer_gpu: bool,
}

impl WorkerRuntimeConfig {
    pub fn new(profile: InstanceProfile, headless: bool) -> Self {
        let jdwp_port = profile.jdwp_port;
        Self {
            profile,
            headless,
            jdwp_port,
            use_in_memory_clipboard: headless,
            prefer_gpu: false,
        }
    }
}

/// Complete per-instance Android 14 runtime owning all Lane A–F subsystems.
pub struct WorkerRuntime {
    profile: InstanceProfile,
    vfs: Arc<JailedVirtualFs>,
    device: DeviceSimulator,
    network: Arc<InstanceNetworkRouter>,
    vm: RustDexVm,
    jit: CraneliftJitEngine,
    jit_symbols: HashMap<MethodKey, String>,
    jit_rejected: HashSet<MethodKey>,
    debug_state: Arc<DebugSessionState>,
    jdwp_handle: Option<JdwpServerHandle>,
    elf_loader: Arm64ElfLoader,
    bionic: Arc<BionicRuntime>,
    logs: Arc<LogRingBuffer>,
    shims: NativeShims,
    framework: FrameworkCore,
    view_tree: ViewTree,
    webview: WebViewManager,
    webview_session_id: u64,
    gms: GmsServices,
    renderer: PureRustRenderer,
    gles: GlesContext,
    media: ZydraMediaController,

    active_package: String,
    active_activity: String,
    active_uses_inflated_layout: bool,
    jvm_env: Option<JvmHostEnvironment>,
    jvm_session: Option<JvmAppSession>,
    loaded_packages: HashSet<String>,
    apk_visuals: HashMap<String, CachedApkVisuals>,
    prefer_gpu: bool,
    privileged_mode: bool,
    boot_ms: u64,
    frame_count: u64,
    tap_count: u64,
    last_action_text: String,
    started_at: Instant,
    shut_down: bool,
}

impl WorkerRuntime {
    /// Bootstrap a new [`WorkerRuntime`], initializing its jailed VirtualFS from `config.profile`.
    pub fn new(config: WorkerRuntimeConfig) -> ZydraResult<Self> {
        let vfs = Arc::new(JailedVirtualFs::open(
            config.profile.id.clone(),
            config.profile.rootfs_dir.clone(),
            config.profile.identity.clone(),
        )?);
        Self::with_vfs(config, vfs)
    }

    /// Bootstrap a new [`WorkerRuntime`] using an already-opened [`JailedVirtualFs`].
    ///
    /// Used by `zydra-worker`'s binary entrypoint so Seatbelt sandboxing can be applied
    /// strictly before any APK, DEX, or ELF binary is opened or executed.
    pub fn with_vfs(config: WorkerRuntimeConfig, vfs: Arc<JailedVirtualFs>) -> ZydraResult<Self> {
        let mut profile = config.profile;
        if config.jdwp_port.is_some() {
            profile.jdwp_port = config.jdwp_port;
        }

        let device = DeviceSimulator::with_state(
            profile.identity.clone(),
            profile.gps,
            profile.sensors,
        );
        let network = Arc::new(InstanceNetworkRouter::new(profile.network.clone()));

        let vfs_dyn: Arc<dyn VirtualFs> = vfs.clone();
        let logs = Arc::new(LogRingBuffer::default());
        let bionic = BionicRuntime::with_process_ids(
            profile.identity.clone(),
            Some(vfs_dyn.clone()),
            Arc::clone(&logs),
            std::process::id(),
            10_000,
        );
        bionic.set_system_property("ro.zydra.instance_id", profile.id.as_str());
        bionic.set_system_property(
            "ro.zydra.privileged",
            if profile.privileged_mode { "1" } else { "0" },
        );

        let elf_loader =
            Arm64ElfLoader::with_resolver(Arc::new(BionicSymbolResolver::new(Arc::clone(&bionic))));
        let shims = NativeShims::open(&vfs_dyn)?;

        let debug_state = Arc::new(DebugSessionState::new());
        let gc_heap_mb = profile.limits.gc_heap_mb.max(1);
        let mut vm = RustDexVm::with_heap_limit_mb(gc_heap_mb);
        let jit = CraneliftJitEngine::new()?;

        let gms = GmsServices::new(profile.id.clone(), profile.gps);
        register_vm_bridges(
            &mut vm,
            Arc::clone(&bionic),
            Arc::clone(&logs),
            Arc::clone(&debug_state),
            gms.availability.is_google_play_services_available(),
            gms.availability.apk_version(),
        );

        let mut framework = FrameworkCore::new(&profile.identity);
        for pkg in &profile.installed_packages {
            framework.packages.register_package(pkg.clone());
        }
        framework.launcher.refresh(&framework.packages);

        let (viewport_w, viewport_h) = effective_viewport(&profile.identity, profile.sensors.orientation_deg);
        let view_tree = ViewTree::mini_launcher(
            viewport_w as i32,
            viewport_h as i32,
            &framework.launcher,
            &profile.identity,
        );

        let webview = WebViewManager::new();
        let webview_cfg =
            WebViewConfig::for_instance(profile.id.clone(), &profile.identity, &profile.network);
        let webview_session_id = webview.create_session(webview_cfg)?;

        let render_cfg = if config.headless {
            RenderConfig::headless(profile.id.clone(), viewport_w, viewport_h)
        } else {
            let mut cfg = RenderConfig::new(profile.id.clone(), viewport_w, viewport_h);
            cfg.prefer_gpu = config.prefer_gpu;
            cfg
        };
        let renderer = PureRustRenderer::new(render_cfg)?;

        let mut gles = GlesContext::new(3);
        gles.viewport(0, 0, viewport_w, viewport_h);

        let media = if config.use_in_memory_clipboard || config.headless {
            ZydraMediaController::new_for_testing()
        } else {
            ZydraMediaController::new()
        };

        let privileged_mode = profile.privileged_mode;
        let ssl_bypass_initial = profile.network.ssl_pinning_bypass;

        let mut runtime = Self {
            profile,
            vfs,
            device,
            network,
            vm,
            jit,
            jit_symbols: HashMap::new(),
            jit_rejected: HashSet::new(),
            debug_state,
            jdwp_handle: None,
            elf_loader,
            bionic,
            logs,
            shims,
            framework,
            view_tree,
            webview,
            webview_session_id,
            gms,
            renderer,
            gles,
            media,
            active_package: MINI_LAUNCHER_PACKAGE.to_string(),
            active_activity: MINI_LAUNCHER_ACTIVITY.to_string(),
            active_uses_inflated_layout: false,
            jvm_env: JvmHostEnvironment::discover(),
            jvm_session: None,
            loaded_packages: HashSet::new(),
            apk_visuals: HashMap::new(),
            prefer_gpu: config.prefer_gpu,
            privileged_mode,
            boot_ms: 0,
            frame_count: 0,
            tap_count: 0,
            last_action_text: "Ready".to_string(),
            started_at: Instant::now(),
            shut_down: false,
        };

        if ssl_bypass_initial {
            runtime.sync_ssl_pinning_bypass(true)?;
        }

        let _ = runtime.push_log(
            LogLevel::Info,
            "ZydraWorker",
            format!(
                "Booted instance {} ({}) model={} headless={}",
                runtime.profile.name,
                runtime.profile.id,
                runtime.profile.identity.model,
                config.headless
            ),
        );

        Ok(runtime)
    }

    /// Bind and spawn the async JDWP TCP server on `127.0.0.1:<port>` (`0` selects an ephemeral port).
    pub async fn bind_jdwp(&mut self, port: u16) -> ZydraResult<u16> {
        if let Some(existing) = self.jdwp_handle.take() {
            existing.shutdown().await;
        }
        let bind_addr = format!("127.0.0.1:{port}");
        let server = JdwpServer::bind(&bind_addr, Arc::clone(&self.debug_state)).await?;
        let actual_port = server.port();
        let handle = server.spawn();
        self.jdwp_handle = Some(handle);
        self.vm.set_jdwp_port(Some(actual_port));
        self.profile.jdwp_port = Some(actual_port);
        info!(port = actual_port, instance = %self.profile.id, "JDWP server listening");
        Ok(actual_port)
    }

    /// Cleanly shut down any running JDWP server and mark the worker shut down.
    pub async fn shutdown(&mut self) {
        if let Some(mut session) = self.jvm_session.take() {
            session.shutdown();
        }
        if let Some(handle) = self.jdwp_handle.take() {
            handle.shutdown().await;
        }
        self.vm.set_jdwp_port(None);
        self.shut_down = true;
    }

    /// Process a single [`WorkerCommand`] and return all emitted [`WorkerEvent`]s.
    pub async fn handle_command(&mut self, cmd: WorkerCommand) -> ZydraResult<Vec<WorkerEvent>> {
        if self.shut_down {
            return Err(ZydraError::Runtime("worker has already shut down".into()));
        }

        match cmd {
            WorkerCommand::Launch { mode } => self.handle_launch(mode),
            WorkerCommand::InstallApk { apk_path } => self.handle_install_apk(&apk_path),
            WorkerCommand::SendInput { event } => self.handle_send_input(event),
            WorkerCommand::CapturePng => self.handle_capture_png(),
            WorkerCommand::DumpUiTree => self.handle_dump_ui_tree(),
            WorkerCommand::SetHeadless { headless } => self.handle_set_headless(headless),
            WorkerCommand::UpdateGps { gps } => self.handle_update_gps(gps),
            WorkerCommand::UpdateSensors { sensors } => self.handle_update_sensors(sensors),
            WorkerCommand::UpdateNetwork { network } => self.handle_update_network(network),
            WorkerCommand::AddHook { hook } => self.handle_add_hook(hook),
            WorkerCommand::RemoveHook { hook_id } => self.handle_remove_hook(&hook_id),
            WorkerCommand::SetPrivileged { enabled } => self.handle_set_privileged(enabled),
            WorkerCommand::GetMetrics => self.handle_get_metrics(),
            WorkerCommand::Shutdown => {
                self.shutdown().await;
                Ok(vec![WorkerEvent::Exited { code: 0 }])
            }
        }
    }

    fn handle_launch(&mut self, mode: LaunchMode) -> ZydraResult<Vec<WorkerEvent>> {
        let boot_start = Instant::now();

        if matches!(mode, LaunchMode::Headless { .. }) {
            self.renderer.set_headless(true);
        }

        // Ensure lightweight APK visuals/icons are cached for all installed packages.
        let installed_pkgs: Vec<String> = self
            .framework
            .packages
            .list_packages()
            .into_iter()
            .map(|p| p.package_name)
            .collect();
        for pkg_name in installed_pkgs {
            self.ensure_package_visuals(&pkg_name);
        }

        // If launching a specific package directly, also check pre-staged `/data/app/<pkg>/base.apk`.
        if let LaunchMode::DirectApk { ref package, .. } = mode {
            self.ensure_package_visuals(package);
        } else if let LaunchMode::Headless {
            package: Some(ref package),
        } = mode
        {
            self.ensure_package_visuals(package);
        }

        let bootstrap = self.framework.launcher.bootstrap_launch_mode(
            &mode,
            &self.framework.packages,
            &mut self.framework.activities,
        )?;

        match bootstrap {
            LaunchBootstrapResult::MiniLauncher { .. } | LaunchBootstrapResult::HeadlessIdle => {
                if let Some(mut session) = self.jvm_session.take() {
                    session.shutdown();
                }
                self.active_package = MINI_LAUNCHER_PACKAGE.to_string();
                self.active_activity = MINI_LAUNCHER_ACTIVITY.to_string();
                self.active_uses_inflated_layout = false;
                self.rebuild_mini_launcher_view_tree();
            }
            LaunchBootstrapResult::DirectApp { component, .. } => {
                self.ensure_package_visuals(&component.package);
                self.active_package = component.package.clone();
                self.active_activity = component.class_name.clone();
                self.tap_count = 0;
                let short_cls = component
                    .class_name
                    .rsplit('.')
                    .next()
                    .unwrap_or(&component.class_name);
                self.last_action_text = format!("Launched {short_cls}");
                let booted_jvm =
                    self.try_boot_jvm_session(&component.package, &component.class_name);
                if !booted_jvm {
                    self.ensure_package_loaded(&component.package)?;
                    self.try_run_class_clinit(&component.class_name);
                    self.rebuild_active_activity_view_tree();
                }
            }
        }

        let surface = if self.jvm_session.is_some() {
            self.frame_count = self.frame_count.saturating_add(1);
            self.renderer.surface_descriptor()
        } else {
            self.render_current_view_tree()?
        };
        self.boot_ms = boot_start.elapsed().as_millis() as u64;

        let _ = self.push_log(
            LogLevel::Info,
            "ActivityManager",
            format!(
                "Displayed {}/{} (+{}ms)",
                self.active_package, self.active_activity, self.boot_ms
            ),
        );

        Ok(vec![WorkerEvent::Ready {
            boot_ms: self.boot_ms,
            surface,
            jdwp_port: self.jdwp_port(),
        }])
    }

    fn handle_install_apk(&mut self, apk_path: &Path) -> ZydraResult<Vec<WorkerEvent>> {
        let bundle = ApkBundle::load_arm64(apk_path)?;
        let installed = self.persist_and_register_bundle(&bundle)?;

        // Persist `base.apk` into `/data/app/<pkg>/base.apk` so `dex2jvm` and Compose/Android
        // resource loading have direct access to the original APK archive.
        if let Ok(raw_apk) = std::fs::read(apk_path) {
            let pkg = &installed.package_name;
            let _ = self
                .vfs
                .write_file(&format!("/data/app/{pkg}/base.apk"), &raw_apk);
            let _ = self.vfs.remove(&format!("/data/app/{pkg}/classes.jvm.jar"));
            let _ = self
                .vfs
                .remove(&format!("/data/app/{pkg}/classes.jvm.meta"));
        }

        // Invalidate previous load state so subsequent `Launch` picks up updated DEX/ELF.
        self.loaded_packages.remove(&installed.package_name);

        let entry = self.push_log(
            LogLevel::Info,
            "PackageManager",
            format!(
                "Installed {} v{} ({} DEX, {} ARM64 libs)",
                installed.package_name,
                installed.version_name,
                bundle.dex_files.len(),
                bundle.native_libs_arm64.len()
            ),
        );

        let mut events = vec![WorkerEvent::Log { entry }];

        if self.active_package == MINI_LAUNCHER_PACKAGE {
            self.rebuild_mini_launcher_view_tree();
            let surface = self.render_current_view_tree()?;
            events.push(WorkerEvent::FrameReady { surface });
        }

        Ok(events)
    }

    fn handle_send_input(&mut self, event: InputEvent) -> ZydraResult<Vec<WorkerEvent>> {
        // When a real Android app is running inside `ZydraJvmHost`, route live touch, swipe,
        // keyboard, text, back, and rotation directly to the live Activity/Compose hierarchy.
        if self.jvm_session.is_some() {
            match &event {
                InputEvent::Home | InputEvent::Key { keycode: 3, .. } => {
                    // Android HOME key/button returns cleanly to the Zydra Mini-Launcher.
                    if let Some(mut session) = self.jvm_session.take() {
                        session.shutdown();
                    }
                    self.active_package = MINI_LAUNCHER_PACKAGE.to_string();
                    self.active_activity = MINI_LAUNCHER_ACTIVITY.to_string();
                    self.framework.launcher.refresh(&self.framework.packages);
                    self.rebuild_mini_launcher_view_tree();
                    let surface = self.render_current_view_tree()?;
                    return Ok(vec![WorkerEvent::FrameReady { surface }]);
                }
                InputEvent::Rotate { degrees } => {
                    let deg = *degrees;
                    self.device.sensors().set_orientation(deg)?;
                    self.profile.sensors.orientation_deg = deg;
                    let (w, h) = effective_viewport(&self.device.identity(), deg);
                    self.renderer.resize(w, h)?;
                    self.gles.viewport(0, 0, w, h);
                    if let Some(session) = self.jvm_session.as_mut() {
                        if let Err(err) = session.resize(w, h) {
                            warn!(error = %err, "ZydraJvmHost resize failed");
                        }
                    }
                    self.frame_count = self.frame_count.saturating_add(1);
                    return Ok(vec![WorkerEvent::FrameReady {
                        surface: self.renderer.surface_descriptor(),
                    }]);
                }
                _ => {
                    self.tap_count = self.tap_count.saturating_add(1);
                    let res = self
                        .jvm_session
                        .as_mut()
                        .expect("checked is_some")
                        .send_input(&event);
                    if let Err(err) = res {
                        warn!(error = %err, "ZydraJvmHost input failed; falling back to PureRustRenderer");
                        if let Some(mut session) = self.jvm_session.take() {
                            session.shutdown();
                        }
                        self.rebuild_active_activity_view_tree();
                        let surface = self.render_current_view_tree()?;
                        return Ok(vec![WorkerEvent::FrameReady { surface }]);
                    }
                    self.frame_count = self.frame_count.saturating_add(1);
                    return Ok(vec![WorkerEvent::FrameReady {
                        surface: self.renderer.surface_descriptor(),
                    }]);
                }
            }
        }

        let action = self.view_tree.dispatch_input(&event);
        let mut ui_changed = action.is_some() || matches!(event, InputEvent::TouchUp { .. });

        if let Some(ui_action) = action {
            match ui_action {
                UiAction::LaunchPackage { package_name } => {
                    self.launch_installed_package(&package_name)?;
                    ui_changed = true;
                }
                UiAction::NavigateBack => {
                    self.framework.activities.on_back_pressed();
                    self.sync_view_tree_with_activity_stack();
                    ui_changed = true;
                }
                UiAction::NavigateHome => {
                    self.active_package = MINI_LAUNCHER_PACKAGE.to_string();
                    self.active_activity = MINI_LAUNCHER_ACTIVITY.to_string();
                    self.framework.launcher.refresh(&self.framework.packages);
                    self.rebuild_mini_launcher_view_tree();
                    ui_changed = true;
                }
                UiAction::TextChanged { view_id, text } => {
                    if self.active_package == MINI_LAUNCHER_PACKAGE && view_id == "launcher_search"
                    {
                        self.framework.launcher.set_search_query(text);
                        self.rebuild_mini_launcher_view_tree();
                        if let Some(search) = self.view_tree.find_by_id_mut("launcher_search") {
                            search.focused = true;
                        }
                    } else {
                        self.last_action_text = format!("Text ({view_id}): {text}");
                    }
                    ui_changed = true;
                }
                UiAction::Click { view_id, text } => {
                    self.tap_count = self.tap_count.saturating_add(1);
                    self.last_action_text = format!("Tapped '{text}' ({view_id}) #{}", self.tap_count);
                    let _ = self.push_log(
                        LogLevel::Debug,
                        "InputDispatcher",
                        format!("Click on {view_id} ('{text}')"),
                    );
                    if self.active_package != MINI_LAUNCHER_PACKAGE {
                        if self.active_uses_inflated_layout {
                            // Preserve inflated EditText / CheckBox / ScrollView state while updating live feedback.
                            if let Some(status) =
                                self.view_tree.find_by_id_mut("activity_last_action")
                            {
                                if let zydra_fw_ui::WidgetKind::TextView {
                                    text: ref mut t, ..
                                } = status.kind
                                {
                                    *t = self.last_action_text.clone();
                                }
                            }
                        } else {
                            self.rebuild_active_activity_view_tree();
                        }
                    }
                    ui_changed = true;
                }
                UiAction::Rotated { degrees } => {
                    self.device.sensors().set_orientation(degrees)?;
                    self.profile.sensors.orientation_deg = degrees;
                    let (w, h) = effective_viewport(&self.device.identity(), degrees);
                    self.renderer.resize(w, h)?;
                    self.gles.viewport(0, 0, w, h);
                    self.view_tree.measure_and_layout(w as i32, h as i32);
                    ui_changed = true;
                }
                UiAction::FocusChanged { .. }
                | UiAction::Scrolled { .. }
                | UiAction::OpenRecents
                | UiAction::KeyEvent { .. } => {
                    ui_changed = true;
                }
            }
        }

        let surface = if self.jvm_session.is_some() {
            self.frame_count = self.frame_count.saturating_add(1);
            self.renderer.surface_descriptor()
        } else if ui_changed {
            self.render_current_view_tree()?
        } else {
            self.renderer.surface_descriptor()
        };

        Ok(vec![WorkerEvent::FrameReady { surface }])
    }

    fn handle_capture_png(&mut self) -> ZydraResult<Vec<WorkerEvent>> {
        if let Some(session) = self.jvm_session.as_mut() {
            match session.capture_png(3) {
                Ok((w, h, png_bytes)) if !png_bytes.is_empty() => {
                    let png_base64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
                    return Ok(vec![WorkerEvent::PngCaptured {
                        width: w,
                        height: h,
                        png_base64,
                    }]);
                }
                Ok(_) => {}
                Err(err) => {
                    warn!(error = %err, "ZydraJvmHost capture_png failed; falling back");
                    if let Some(mut s) = self.jvm_session.take() {
                        s.shutdown();
                    }
                    self.rebuild_active_activity_view_tree();
                    let _ = self.render_current_view_tree();
                }
            }
        }
        if self.frame_count == 0 {
            let _ = self.render_current_view_tree()?;
        }
        let png_bytes = self.renderer.capture_png()?;
        let desc = self.renderer.surface_descriptor();
        let png_base64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
        Ok(vec![WorkerEvent::PngCaptured {
            width: desc.width,
            height: desc.height,
            png_base64,
        }])
    }

    fn handle_dump_ui_tree(&mut self) -> ZydraResult<Vec<WorkerEvent>> {
        if let Some(session) = self.jvm_session.as_mut() {
            if let Ok(root) = session.dump_ui_tree() {
                return Ok(vec![WorkerEvent::UiTree { root }]);
            }
        }
        let root = self.view_tree.dump_ui_tree(&self.active_package);
        Ok(vec![WorkerEvent::UiTree { root }])
    }

    fn handle_set_headless(&mut self, headless: bool) -> ZydraResult<Vec<WorkerEvent>> {
        if !headless && self.prefer_gpu {
            self.renderer.set_prefer_gpu(true);
        }
        self.renderer.set_headless(headless);

        let surface = if !headless {
            self.render_current_view_tree()?
        } else {
            self.renderer.surface_descriptor()
        };
        Ok(vec![WorkerEvent::FrameReady { surface }])
    }

    fn handle_update_gps(&mut self, gps: GpsPoint) -> ZydraResult<Vec<WorkerEvent>> {
        self.device.set_gps(gps);
        self.gms.location.update_location(gps);
        self.profile.gps = gps;

        if let Some(session) = self.jvm_session.as_mut() {
            let _ = session.update_gps(gps);
        } else if self.active_package != MINI_LAUNCHER_PACKAGE {
            self.rebuild_active_activity_view_tree();
        }

        let entry = self.push_log(
            LogLevel::Debug,
            "LocationManager",
            format!("Updated GPS ({:.5}, {:.5})", gps.latitude, gps.longitude),
        );
        Ok(vec![WorkerEvent::Log { entry }])
    }

    fn handle_update_sensors(&mut self, sensors: SensorState) -> ZydraResult<Vec<WorkerEvent>> {
        self.device.sensors().set_state(sensors)?;
        self.profile.sensors = sensors;

        let (w, h) = effective_viewport(&self.device.identity(), sensors.orientation_deg);
        let desc = self.renderer.surface_descriptor();
        if desc.width != w || desc.height != h {
            self.renderer.resize(w, h)?;
            self.gles.viewport(0, 0, w, h);
            self.view_tree.measure_and_layout(w as i32, h as i32);
            if let Some(session) = self.jvm_session.as_mut() {
                let _ = session.resize(w, h);
            }
        }

        let entry = self.push_log(
            LogLevel::Debug,
            "SensorService",
            format!(
                "Updated sensors: battery={}% orientation={}deg",
                sensors.battery_level, sensors.orientation_deg
            ),
        );
        Ok(vec![WorkerEvent::Log { entry }])
    }

    fn handle_update_network(&mut self, network: NetworkProfile) -> ZydraResult<Vec<WorkerEvent>> {
        self.network.update_profile(network.clone())?;
        self.profile.network = network.clone();
        self.sync_ssl_pinning_bypass(network.ssl_pinning_bypass)?;

        // Refresh jailed WebView session config so proxy / SSL bypass flags stay synchronized.
        let _ = self.webview.destroy_session(self.webview_session_id);
        let next_cfg = WebViewConfig::for_instance(
            self.profile.id.clone(),
            &self.device.identity(),
            &network,
        );
        self.webview_session_id = self.webview.create_session(next_cfg)?;

        if self.active_package != MINI_LAUNCHER_PACKAGE {
            self.rebuild_active_activity_view_tree();
        }

        let entry = self.push_log(
            LogLevel::Info,
            "ConnectivityService",
            format!(
                "Updated network profile (offline={}, mitm={}, ssl_pinning_bypass={})",
                network.offline, network.mitm_enabled, network.ssl_pinning_bypass
            ),
        );
        Ok(vec![WorkerEvent::Log { entry }])
    }

    fn handle_add_hook(&mut self, hook: HookSpec) -> ZydraResult<Vec<WorkerEvent>> {
        self.vm.install_hook(hook.clone())?;
        self.debug_state.add_hook(hook.clone());
        let entry = self.push_log(
            LogLevel::Info,
            "ZydraHook",
            format!(
                "Installed hook '{}' on {}.{}",
                hook.id, hook.class_name, hook.method_name
            ),
        );
        Ok(vec![WorkerEvent::Log { entry }])
    }

    fn handle_remove_hook(&mut self, hook_id: &str) -> ZydraResult<Vec<WorkerEvent>> {
        self.vm.remove_hook(hook_id)?;
        self.debug_state.remove_hook(hook_id);
        let entry = self.push_log(
            LogLevel::Info,
            "ZydraHook",
            format!("Removed hook '{hook_id}'"),
        );
        Ok(vec![WorkerEvent::Log { entry }])
    }

    fn handle_set_privileged(&mut self, enabled: bool) -> ZydraResult<Vec<WorkerEvent>> {
        self.privileged_mode = enabled;
        self.profile.privileged_mode = enabled;
        let val = if enabled { "1" } else { "0" };
        self.bionic.set_system_property("ro.zydra.privileged", val);
        let _ = self.framework.properties.set("persist.zydra.privileged", val);

        if self.active_package != MINI_LAUNCHER_PACKAGE {
            self.rebuild_active_activity_view_tree();
        }

        let entry = self.push_log(
            LogLevel::Info,
            "ZydraShell",
            format!("Privileged mode set to {enabled}"),
        );
        Ok(vec![WorkerEvent::Log { entry }])
    }

    fn handle_get_metrics(&self) -> ZydraResult<Vec<WorkerEvent>> {
        let pid = std::process::id();
        let rss_bytes = process_rss_bytes(pid)
            .or_else(|_| current_process_max_rss_bytes())
            .unwrap_or(0);
        let rss_mb = (rss_bytes as f64) / (1024.0 * 1024.0);
        let gc_heap_mb = (self.vm.heap_usage_bytes() as f64) / (1024.0 * 1024.0);
        let elapsed_secs = self.started_at.elapsed().as_secs_f32().max(0.001);
        let fps = if self.renderer.is_headless() || self.frame_count == 0 {
            0.0
        } else {
            (self.frame_count as f32 / elapsed_secs).min(120.0)
        };
        let active_threads = self.debug_state.all_thread_ids().len().max(1) as u32;

        let metrics = InstanceMetrics {
            rss_mb,
            gc_heap_mb,
            cpu_pct: 0.0,
            boot_ms: self.boot_ms,
            fps,
            frame_count: self.frame_count,
            active_threads,
            pid: Some(pid),
        };
        Ok(vec![WorkerEvent::Metrics { metrics }])
    }

    fn persist_and_register_bundle(&mut self, bundle: &ApkBundle) -> ZydraResult<InstalledPackage> {
        let pkg = bundle.manifest.package.as_str();
        if pkg.trim().is_empty() {
            return Err(ZydraError::Format(
                "APK manifest has an empty package name".into(),
            ));
        }

        // 1. Validate every DEX file with `zydra-dex` BEFORE persisting anything.
        //    For complex production APKs using opcodes outside the verifier subset, still
        //    validate full DEX structure/checksum via `DexFile::parse`.
        let mut combined_crc: u32 = 0;
        for dex in &bundle.dex_files {
            match verify_dex_bytes(&dex.bytes) {
                Ok(summary) => {
                    combined_crc ^= summary.crc32;
                    debug!(
                        package = pkg,
                        dex = %dex.name,
                        version = summary.version,
                        classes = summary.class_count,
                        methods = summary.method_count,
                        "verified APK DEX payload"
                    );
                }
                Err(verify_err) => {
                    let parsed = DexFile::parse(&dex.bytes)?;
                    combined_crc ^= self.shims.crc32(&dex.bytes);
                    warn!(
                        package = pkg,
                        dex = %dex.name,
                        version = parsed.header.version,
                        classes = parsed.class_defs.len(),
                        error = %verify_err,
                        "DEX parsed cleanly with unverified extended opcode(s); continuing"
                    );
                }
            }
        }

        // 2. Materialize jailed VFS layout under `/data/app/<pkg>` and `/data/data/<pkg>`.
        let app_dir = format!("/data/app/{pkg}");
        let dex_dir = format!("{app_dir}/dex");
        let lib_dir = format!("{app_dir}/lib/arm64-v8a");
        let assets_dir = format!("{app_dir}/assets");
        let _ = self.vfs.remove(&dex_dir);
        let _ = self.vfs.remove(&lib_dir);
        self.vfs.mkdir_all(&dex_dir)?;
        self.vfs.mkdir_all(&lib_dir)?;
        self.vfs.mkdir_all(&format!("/data/data/{pkg}/files"))?;
        self.vfs
            .mkdir_all(&format!("/data/data/{pkg}/shared_prefs"))?;
        self.vfs.mkdir_all(&format!("/data/data/{pkg}/databases"))?;

        let mut seen_dex_names = HashSet::new();
        for (idx, dex) in bundle.dex_files.iter().enumerate() {
            let file_name = if seen_dex_names.insert(dex.name.clone()) {
                dex.name.clone()
            } else {
                format!("split{idx}_{}", dex.name)
            };
            self.vfs
                .write_file(&format!("{dex_dir}/{file_name}"), &dex.bytes)?;
        }

        for lib in &bundle.native_libs_arm64 {
            self.vfs
                .write_file(&format!("{lib_dir}/{}", lib.soname), &lib.bytes)?;
        }

        for (rel_path, bytes) in &bundle.assets {
            self.vfs
                .write_file(&format!("{assets_dir}/{rel_path}"), bytes)?;
        }

        // 3. Cache compact UI visuals/layouts/icons & register package in FrameworkCore.
        let visuals = CachedApkVisuals::from_bundle(bundle);
        self.apk_visuals.insert(pkg.to_string(), visuals);

        let installed = bundle.to_installed_package(PathBuf::from(&app_dir));
        self.shims
            .record_installed_package(&installed, &bundle.sha256, combined_crc)?;
        self.framework.packages.register_package(installed.clone());
        self.profile
            .installed_packages
            .retain(|existing| existing.package_name != installed.package_name);
        self.profile.installed_packages.push(installed.clone());
        self.framework.launcher.refresh(&self.framework.packages);

        Ok(installed)
    }

    fn ensure_package_visuals(&mut self, package_name: &str) {
        if self.apk_visuals.contains_key(package_name) {
            return;
        }
        let base_apk_path = format!("/data/app/{package_name}/base.apk");
        let Ok(apk_bytes) = self.vfs.read_file(&base_apk_path) else {
            return;
        };
        match ApkBundle::from_bytes(&apk_bytes, Some("base.apk")) {
            Ok(bundle) => {
                let visuals = CachedApkVisuals::from_bundle(&bundle);
                self.apk_visuals.insert(package_name.to_string(), visuals);
                if !self.framework.packages.is_installed(package_name) {
                    let installed =
                        bundle.to_installed_package(PathBuf::from(format!("/data/app/{package_name}")));
                    self.framework.packages.register_package(installed.clone());
                    self.profile
                        .installed_packages
                        .retain(|p| p.package_name != installed.package_name);
                    self.profile.installed_packages.push(installed);
                    self.framework.launcher.refresh(&self.framework.packages);
                }
            }
            Err(err) => {
                debug!(package = package_name, error = %err, "skipped APK visuals preload");
            }
        }
    }

    fn ensure_package_loaded(&mut self, package_name: &str) -> ZydraResult<()> {
        self.ensure_package_visuals(package_name);
        if self.loaded_packages.contains(package_name) {
            return Ok(());
        }

        let app_dir = format!("/data/app/{package_name}");
        let dex_dir = format!("{app_dir}/dex");
        let lib_dir = format!("{app_dir}/lib/arm64-v8a");

        // If `dex/` hasn't been unpacked yet, check if `base.apk` was placed by `zydrad`.
        let mut dex_entries = self
            .vfs
            .list_dir(&dex_dir)
            .unwrap_or_default()
            .into_iter()
            .filter(|name| name.ends_with(".dex"))
            .collect::<Vec<_>>();

        if dex_entries.is_empty() {
            let base_apk_path = format!("{app_dir}/base.apk");
            if let Ok(apk_bytes) = self.vfs.read_file(&base_apk_path) {
                let bundle = ApkBundle::from_bytes_arm64(&apk_bytes, Some("base.apk"))?;
                let _ = self.persist_and_register_bundle(&bundle)?;
                dex_entries = self
                    .vfs
                    .list_dir(&dex_dir)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|name| name.ends_with(".dex"))
                    .collect::<Vec<_>>();
            }
        }

        dex_entries.sort_by(|a, b| dex_sort_key(a).cmp(&dex_sort_key(b)));

        for dex_name in &dex_entries {
            let dex_vfs_path = format!("{dex_dir}/{dex_name}");
            let bytes = self.vfs.read_file(&dex_vfs_path)?;
            if let Err(err) = verify_dex_bytes(&bytes) {
                let _ = DexFile::parse(&bytes)?;
                debug!(
                    package = package_name,
                    dex = %dex_name,
                    error = %err,
                    "loading DEX with extended opcodes into VM"
                );
            }
            let module_name = format!("{package_name}:{dex_name}");
            if let Err(err) = self.vm.load_dex_bytes(&module_name, &bytes) {
                warn!(
                    package = package_name,
                    dex = %dex_name,
                    error = %err,
                    "VM skipped unsupported DEX module during load"
                );
            }
        }

        // Sync loaded classes into JDWP `DebugSessionState`.
        for cls in self.vm.loaded_classes() {
            self.debug_state.register_class(cls);
        }

        // Load any `arm64-v8a` `.so` libraries via `Arm64ElfLoader` (resilient on complex NDK libs).
        let mut so_entries = self
            .vfs
            .list_dir(&lib_dir)
            .unwrap_or_default()
            .into_iter()
            .filter(|name| name.ends_with(".so"))
            .collect::<Vec<_>>();
        so_entries.sort();

        for soname in &so_entries {
            let so_path = format!("{lib_dir}/{soname}");
            let so_bytes = self.vfs.read_file(&so_path)?;
            match self.elf_loader.load_library(soname, &so_bytes) {
                Ok(base) => {
                    debug!(
                        package = package_name,
                        soname,
                        base = format!("0x{base:x}"),
                        "loaded ARM64 native library"
                    );
                }
                Err(err) => {
                    warn!(
                        package = package_name,
                        soname,
                        error = %err,
                        "deferred unshimmed ARM64 native library"
                    );
                }
            }
        }

        self.loaded_packages.insert(package_name.to_string());
        Ok(())
    }

    fn launch_installed_package(&mut self, package_name: &str) -> ZydraResult<()> {
        self.ensure_package_visuals(package_name);
        let intent = self
            .framework
            .packages
            .resolve_main_launcher_intent(package_name)
            .ok_or_else(|| {
                ZydraError::NotFound(format!(
                    "no launchable main activity for package '{package_name}'"
                ))
            })?;
        let component = intent.component.clone().ok_or_else(|| {
            ZydraError::Internal(format!("resolved launcher intent missing component for '{package_name}'"))
        })?;
        self.framework.activities.start_activity(intent)?;
        self.active_package = component.package;
        self.active_activity = component.class_name.clone();
        self.tap_count = 0;
        self.last_action_text = format!("Launched {package_name}");
        let pkg = self.active_package.clone();
        let act = self.active_activity.clone();
        if !self.try_boot_jvm_session(&pkg, &act) {
            self.ensure_package_loaded(&pkg)?;
            self.try_run_class_clinit(&act);
            self.rebuild_active_activity_view_tree();
        }
        Ok(())
    }

    fn try_boot_jvm_session(&mut self, package_name: &str, activity_class: &str) -> bool {
        if let Some(mut prev) = self.jvm_session.take() {
            prev.shutdown();
        }
        let Some(env) = self.jvm_env.clone() else {
            return false;
        };

        let apk_path = self
            .profile
            .rootfs_dir
            .join("data/app")
            .join(package_name)
            .join("base.apk");
        if !apk_path.is_file() {
            return false;
        }

        // Skip synthetic unit-test APKs whose minimal DEX has 0 class_defs (size <= 512 bytes).
        let apk_len = std::fs::metadata(&apk_path).map_or(0, |m| m.len());
        if apk_len < 4096 {
            let has_real_dex = self
                .vfs
                .read_file(&format!("/data/app/{package_name}/dex/classes.dex"))
                .ok()
                .and_then(|bytes| {
                    DexFile::parse_with_options(
                        &bytes,
                        zydra_dex::DexParseOptions {
                            verify_checksum: false,
                            verify_signature: false,
                        },
                    )
                    .ok()
                })
                .is_some_and(|dex| !dex.class_defs.is_empty());
            if !has_real_dex {
                return false;
            }
        }

        let (application_class, providers) = self
            .apk_visuals
            .get(package_name)
            .map(|v| (v.application_name.clone(), v.providers.clone()))
            .unwrap_or((None, Vec::new()));

        let identity = self.device.identity();
        let (w, h) = effective_viewport(&identity, self.profile.sensors.orientation_deg);
        let spec = JvmLaunchSpec {
            instance_id: self.profile.id.as_str().to_string(),
            package_name: package_name.to_string(),
            activity_class: activity_class.to_string(),
            application_class,
            providers,
            apk_path,
            rootfs_dir: self.profile.rootfs_dir.clone(),
            width: w,
            height: h,
            identity,
        };

        match JvmAppSession::launch(&env, &spec, Arc::clone(&self.logs)) {
            Ok(mut session) => {
                if let Some(err) = session.boot_error() {
                    let msg = err.to_string();
                    session.shutdown();
                    let _ = self.push_log(
                        LogLevel::Warn,
                        "ZydraJvmHost",
                        format!(
                            "JVM host fell back to PureRustRenderer for {package_name}/{activity_class}: {msg}"
                        ),
                    );
                    return false;
                }
                let _ = self.push_log(
                    LogLevel::Info,
                    "ZydraJvmHost",
                    format!("Running {package_name}/{activity_class} natively on OpenJDK ARM64 (VM-free)"),
                );
                self.jvm_session = Some(session);
                true
            }
            Err(err) => {
                warn!(
                    package = package_name,
                    activity = activity_class,
                    error = %err,
                    "ZydraJvmHost launch failed; falling back to PureRustRenderer"
                );
                let _ = self.push_log(
                    LogLevel::Warn,
                    "ZydraJvmHost",
                    format!("JVM launch fallback ({package_name}): {err}"),
                );
                false
            }
        }
    }

    fn try_run_class_clinit(&mut self, class_name: &str) {
        let key = MethodKey::new(class_name, "<clinit>", "()V");
        if self.vm.loaded_methods().contains(&key) {
            if let Err(err) = self
                .vm
                .invoke_method(&key.class_descriptor, "<clinit>", "()V", &[])
            {
                warn!(class = class_name, %err, "class <clinit> failed during launch");
            }
        }
    }

    fn sync_view_tree_with_activity_stack(&mut self) {
        if let Some(top) = self.framework.activities.current_resumed() {
            if top.component.package == MINI_LAUNCHER_PACKAGE {
                self.active_package = MINI_LAUNCHER_PACKAGE.to_string();
                self.active_activity = MINI_LAUNCHER_ACTIVITY.to_string();
                self.rebuild_mini_launcher_view_tree();
            } else {
                self.active_package = top.component.package.clone();
                self.active_activity = top.component.class_name.clone();
                self.rebuild_active_activity_view_tree();
            }
        } else {
            self.active_package = MINI_LAUNCHER_PACKAGE.to_string();
            self.active_activity = MINI_LAUNCHER_ACTIVITY.to_string();
            self.rebuild_mini_launcher_view_tree();
        }
    }

    fn rebuild_mini_launcher_view_tree(&mut self) {
        let identity = self.device.identity();
        let (w, h) = effective_viewport(&identity, self.device.sensors().state().orientation_deg);
        let icons: HashMap<String, Arc<DecodedBitmap>> = self
            .apk_visuals
            .iter()
            .filter_map(|(pkg, vis)| vis.icon.as_ref().map(|ic| (pkg.clone(), Arc::clone(ic))))
            .collect();
        self.active_uses_inflated_layout = false;
        self.view_tree = ViewTree::mini_launcher_with_icons(
            w as i32,
            h as i32,
            &self.framework.launcher,
            &identity,
            icons,
        );
    }

    fn rebuild_active_activity_view_tree(&mut self) {
        let identity = self.device.identity();
        let sensors = self.device.sensors().state();
        let (w, h) = effective_viewport(&identity, sensors.orientation_deg);
        let (app_label, version_name) = self
            .framework
            .packages
            .get_package(&self.active_package)
            .map(|p| (p.label.clone(), p.version_name.clone()))
            .unwrap_or_else(|| (self.active_package.clone(), "1.0".to_string()));

        let visuals = self.apk_visuals.get(&self.active_package);
        let app_icon = visuals.and_then(|v| v.icon.clone());
        let theme_colors = visuals
            .map(|v| v.theme_colors.clone())
            .unwrap_or_default();
        let framework = visuals.map(|v| &v.framework);
        let native_lib_names: &[String] = visuals.map_or(&[], |v| v.native_lib_names.as_slice());
        let display_strings: &[(String, String)] =
            visuals.map_or(&[], |v| v.display_strings.as_slice());
        let layout_count = visuals.map_or(0, |v| v.layout_count);
        let res_file_count = visuals.map_or(0, |v| v.res_file_count);
        let native_lib_count = self
            .elf_loader
            .loaded_libraries()
            .len()
            .max(native_lib_names.len());

        let params = ActivityViewParams {
            package_name: &self.active_package,
            activity_name: &self.active_activity,
            app_label: &app_label,
            version_name: &version_name,
            dex_method_count: self.vm.loaded_methods().len(),
            native_lib_count,
            tap_count: self.tap_count,
            last_action_text: &self.last_action_text,
            identity: &identity,
            gps: self.device.current_gps(),
            sensors,
            ssl_pinning_bypass: self.network.ssl_pinning_bypass_enabled(),
            privileged_mode: self.privileged_mode,
            app_icon,
            theme_colors,
            framework,
            native_lib_names,
            display_strings,
            layout_count,
            res_file_count,
        };

        if let Some((layout_name, inflated_root)) =
            visuals.and_then(|v| v.inflate_activity_layout(&self.active_activity, identity.density_dpi))
        {
            self.active_uses_inflated_layout = true;
            self.view_tree = build_inflated_activity_view_tree(
                w as i32,
                h as i32,
                &layout_name,
                inflated_root,
                &params,
            );
        } else {
            self.active_uses_inflated_layout = false;
            self.view_tree = build_activity_view_tree(w as i32, h as i32, &params);
        }
    }

    fn render_current_view_tree(&mut self) -> ZydraResult<SurfaceDescriptor> {
        let commands = self.view_tree.render_to_commands();
        let surface = self.renderer.submit_commands(&commands)?;
        self.frame_count = self.frame_count.saturating_add(1);
        Ok(surface)
    }

    fn sync_ssl_pinning_bypass(&mut self, enabled: bool) -> ZydraResult<()> {
        if enabled {
            let hook = HookSpec {
                id: AUTO_SSL_BYPASS_HOOK_ID.to_string(),
                class_name: "*".to_string(),
                method_name: "*".to_string(),
                descriptor: None,
                hook: HookKind::SslPinningBypass,
                enabled: true,
            };
            self.vm.install_hook(hook.clone())?;
            self.debug_state.add_hook(hook);
        } else {
            let _ = self.vm.remove_hook(AUTO_SSL_BYPASS_HOOK_ID);
            self.debug_state.remove_hook(AUTO_SSL_BYPASS_HOOK_ID);
        }
        Ok(())
    }

    fn push_log(&self, level: LogLevel, tag: &str, message: String) -> LogEntry {
        let pid = std::process::id();
        let entry = LogEntry {
            timestamp_ms: now_timestamp_ms(),
            level,
            tag: tag.to_string(),
            pid,
            tid: pid,
            message,
        };
        self.logs.push(entry.clone());
        entry
    }

    /// Promote all hot numeric Dalvik bytecode methods into native ARM64 machine code via
    /// [`CraneliftJitEngine`]. Returns the number of newly compiled functions.
    pub fn promote_hot_methods(&mut self) -> usize {
        let hot = self.vm.hot_methods();
        let mut newly_compiled = 0usize;

        for info in hot {
            if self.jit_symbols.contains_key(&info.key) || self.jit_rejected.contains(&info.key) {
                continue;
            }
            let sym = sanitize_jit_symbol(&info.key);
            match self.jit.compile_dalvik_register_frame(
                &sym,
                info.registers_size,
                info.ins_size,
                &info.insns,
            ) {
                Ok(compiled_name) => {
                    self.jit_symbols.insert(info.key, compiled_name);
                    newly_compiled += 1;
                }
                Err(err) => {
                    debug!(
                        class = %info.key.class_descriptor,
                        method = %info.key.method_name,
                        %err,
                        "method outside numeric Cranelift JIT subset; keeping in interpreter"
                    );
                    self.jit_rejected.insert(info.key);
                }
            }
        }

        newly_compiled
    }

    /// Invoke a method in the DEX VM, promoting hot methods into Cranelift JIT and executing
    /// via native ARM64 JIT when compiled (and when no runtime hooks are active).
    pub fn invoke_method_auto(
        &mut self,
        class_descriptor: &str,
        method_name: &str,
        proto_descriptor: &str,
        args: &[DexValue],
    ) -> ZydraResult<DexValue> {
        let key = MethodKey::new(class_descriptor, method_name, proto_descriptor);
        let has_hooks = !self.vm.list_hooks().is_empty();
        if !has_hooks {
            if let Some(sym) = self.jit_symbols.get(&key) {
                if let Ok(val) = self.jit.call_dex_values(sym, args) {
                    return Ok(val);
                }
            }
        }

        let result = self
            .vm
            .invoke_method(class_descriptor, method_name, proto_descriptor, args)?;
        self.promote_hot_methods();
        Ok(result)
    }

    // --- Read/write accessors for unit & integration testing and diagnostics ---

    pub fn profile(&self) -> &InstanceProfile {
        &self.profile
    }

    pub fn vfs(&self) -> &Arc<JailedVirtualFs> {
        &self.vfs
    }

    pub fn device(&self) -> &DeviceSimulator {
        &self.device
    }

    pub fn network(&self) -> &Arc<InstanceNetworkRouter> {
        &self.network
    }

    pub fn vm(&self) -> &RustDexVm {
        &self.vm
    }

    pub fn vm_mut(&mut self) -> &mut RustDexVm {
        &mut self.vm
    }

    pub fn jit(&self) -> &CraneliftJitEngine {
        &self.jit
    }

    pub fn debug_state(&self) -> &Arc<DebugSessionState> {
        &self.debug_state
    }

    pub fn jdwp_port(&self) -> Option<u16> {
        self.jdwp_handle.as_ref().map(JdwpServerHandle::port)
    }

    pub fn elf_loader(&self) -> &Arm64ElfLoader {
        &self.elf_loader
    }

    pub fn bionic(&self) -> &Arc<BionicRuntime> {
        &self.bionic
    }

    pub fn logs(&self) -> &Arc<LogRingBuffer> {
        &self.logs
    }

    pub fn shims(&self) -> &NativeShims {
        &self.shims
    }

    pub fn framework(&self) -> &FrameworkCore {
        &self.framework
    }

    pub fn view_tree(&self) -> &ViewTree {
        &self.view_tree
    }

    pub fn webview(&self) -> &WebViewManager {
        &self.webview
    }

    pub fn webview_session_id(&self) -> u64 {
        self.webview_session_id
    }

    pub fn gms(&self) -> &GmsServices {
        &self.gms
    }

    pub fn renderer(&self) -> &PureRustRenderer {
        &self.renderer
    }

    pub fn gles(&self) -> &GlesContext {
        &self.gles
    }

    pub fn gles_mut(&mut self) -> &mut GlesContext {
        &mut self.gles
    }

    pub fn media(&self) -> &ZydraMediaController {
        &self.media
    }

    pub fn active_package(&self) -> &str {
        &self.active_package
    }

    pub fn active_activity(&self) -> &str {
        &self.active_activity
    }

    pub fn privileged_mode(&self) -> bool {
        self.privileged_mode
    }

    pub fn tap_count(&self) -> u64 {
        self.tap_count
    }

    pub fn is_shut_down(&self) -> bool {
        self.shut_down
    }

    pub fn active_uses_inflated_layout(&self) -> bool {
        self.active_uses_inflated_layout
    }

    pub fn active_uses_jvm_host(&self) -> bool {
        self.jvm_session.is_some()
    }

    pub fn recent_logs(&self, limit: usize) -> Vec<LogEntry> {
        if limit == 0 {
            self.logs.all()
        } else {
            self.logs.recent(limit)
        }
    }

    pub fn recent_http_traffic(&self, limit: usize) -> Vec<HttpTrafficEntry> {
        self.network.recent_traffic(limit)
    }

    pub fn update_identity(&mut self, identity: DeviceIdentity) {
        self.profile.identity = identity.clone();
        self.device.set_identity(identity);
        let (w, h) = effective_viewport(&self.device.identity(), self.profile.sensors.orientation_deg);
        let _ = self.renderer.resize(w, h);
        self.gles.viewport(0, 0, w, h);
        if self.active_package == MINI_LAUNCHER_PACKAGE {
            self.rebuild_mini_launcher_view_tree();
        } else {
            self.rebuild_active_activity_view_tree();
        }
        let _ = self.render_current_view_tree();
    }
}

/// Run the newline-delimited JSON stdin/stdout [`WorkerCommand`] / [`WorkerEvent`] event loop.
pub async fn run_ndjson_loop<R, W>(
    runtime: &mut WorkerRuntime,
    reader: R,
    mut writer: W,
) -> ZydraResult<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut lines = reader.lines();

    while let Some(raw_line) = lines.next_line().await? {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let events = match serde_json::from_str::<WorkerCommand>(trimmed) {
            Ok(cmd) => match runtime.handle_command(cmd).await {
                Ok(evts) => evts,
                Err(err) => vec![WorkerEvent::Error {
                    message: err.to_string(),
                }],
            },
            Err(err) => vec![WorkerEvent::Error {
                message: format!("invalid WorkerCommand JSON: {err}"),
            }],
        };

        for event in events {
            write_event_line(&mut writer, &event).await?;
        }

        if runtime.is_shut_down() {
            break;
        }
    }

    if !runtime.is_shut_down() {
        runtime.shutdown().await;
    }

    Ok(())
}

async fn write_event_line<W: AsyncWrite + Unpin>(
    writer: &mut W,
    event: &WorkerEvent,
) -> ZydraResult<()> {
    let mut serialized = serde_json::to_string(event)
        .map_err(|err| ZydraError::Protocol(format!("failed serializing WorkerEvent: {err}")))?;
    serialized.push('\n');
    writer.write_all(serialized.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

fn effective_viewport(identity: &zydra_types::DeviceIdentity, orientation_deg: u16) -> (u32, u32) {
    let w = identity.screen_width.max(1);
    let h = identity.screen_height.max(1);
    if orientation_deg == 90 || orientation_deg == 270 {
        (h, w)
    } else {
        (w, h)
    }
}

fn dex_sort_key(name: &str) -> (u32, &str) {
    if name == "classes.dex" {
        return (1, name);
    }
    if let Some(num) = name
        .strip_prefix("classes")
        .and_then(|s| s.strip_suffix(".dex"))
        .and_then(|digits| digits.parse::<u32>().ok())
    {
        return (num, name);
    }
    (u32::MAX, name)
}

fn sanitize_jit_symbol(key: &MethodKey) -> String {
    let raw = format!(
        "zydra_jit_{}_{}_{}",
        key.class_descriptor, key.method_name, key.proto_descriptor
    );
    raw.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}
