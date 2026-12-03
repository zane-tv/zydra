//! Headless unit & integration tests for `zydra-desktop` (zero GUI window required).
//!
//! Covers:
//! 1. Zero-config bootstrap: automatic embedded `ZydraDaemon` (APFS CoW + `ApkBundle` + real host
//!    RAM + Unix JSON-RPC + REST/WS/MCP + ADB host server) AND transparent external `ZydraClient`
//!    reuse when a daemon is already listening on the Unix socket.
//! 2. Full Fleet lifecycle via `ControllerBridge`: empty-state refresh -> create -> start ->
//!    capture PNG -> toggle headless -> clone (APFS CoW) -> batch stop/start -> delete.
//! 3. Full Focus Player action dispatch: input, rotate, network, GPS, sensors, identity + VFS
//!    `build.prop`, CoW snapshots (create/restore/delete), UI tree + tap node, hooks
//!    (add/toggle/remove), virtual `su` + ADB shell execution, recording start/stop, logs & HTTP.
//! 4. Real ARM64 APK installation, ARM32-only APK rejection, and clean error propagation across
//!    invalid/missing/duplicate/stopped operations.
//! 5. Periodic telemetry poller live updates and `+ New Instance` preset modal state logic.

use crate::backend::{BackendMode, BootstrapConfig};
use crate::bridge::{BridgeCommand, BridgeEvent, ControllerBridge, ToastKind};
use crate::create_modal::CreateInstanceModalState;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;
use zydra_apk::{TestApkSpec, build_minimal_test_apk, build_test_apk};
use zydra_device::DevicePreset;
use zydra_types::{
    GpsPoint, HookKind, HookSpec, InputEvent, InstanceId, InstanceProfile, InstanceStatus,
    NetworkProfile, ProxyKind, SensorState,
};
use zydra_ui_fleet::FleetAction;
use zydra_ui_player::PlayerAction;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "zydra-desktop-test-{}-{}-{n}",
            std::process::id(),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create isolated test temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Synchronously wait for the next [`BridgeEvent`] satisfying `pred` within `timeout`.
fn wait_for_event<T>(
    rx: &mut UnboundedReceiver<BridgeEvent>,
    timeout: Duration,
    mut pred: impl FnMut(BridgeEvent) -> Option<T>,
) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        match rx.try_recv() {
            Ok(ev) => {
                if let Some(matched) = pred(ev) {
                    return matched;
                }
            }
            Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for expected BridgeEvent after {timeout:?}"
                );
                std::thread::sleep(Duration::from_millis(8));
            }
            Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                panic!("BridgeEvent channel disconnected before expected event arrived");
            }
        }
    }
}

fn wait_for_socket_ready(path: &Path, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for embedded Unix socket at {}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn zero_config_bootstrap_starts_embedded_daemon_and_reuses_external_daemon() {
    let tmp = TempDirGuard::new("bootstrap");
    let mut cfg = BootstrapConfig::isolated(tmp.path());
    cfg.start_network_servers = true;
    cfg.api_bind = "127.0.0.1:0".to_string();
    cfg.adb_server_port = Some(0);
    cfg.start_unix_socket = true;

    // 1. First launch finds no external daemon -> starts embedded ZydraDaemon with API + ADB + Unix RPC.
    let embedded_bridge = ControllerBridge::start(cfg.clone(), None).expect("start embedded");
    match embedded_bridge.backend_mode() {
        BackendMode::EmbeddedDaemon {
            api_bind,
            adb_server_port,
            socket_path,
            ..
        } => {
            assert!(api_bind.is_some(), "expected ephemeral REST/WS/MCP server to bind");
            assert!(adb_server_port.is_some(), "expected ephemeral ADB server to bind");
            wait_for_socket_ready(socket_path, Duration::from_secs(3));
        }
        other => panic!("expected EmbeddedDaemon mode, got {other:?}"),
    }

    // 2. Second launch pointed at the exact same socket automatically connects as ZydraClient!
    let mut client_cfg = BootstrapConfig::isolated(tmp.path());
    client_cfg.start_network_servers = false;
    let client_bridge =
        ControllerBridge::start(client_cfg, None).expect("connect to running embedded daemon");
    assert!(
        matches!(client_bridge.backend_mode(), BackendMode::ExternalDaemon { .. }),
        "expected ExternalDaemon reuse via ZydraClient, got {:?}",
        client_bridge.backend_mode()
    );

    // 3. Instance created through the external client bridge appears in the embedded daemon!
    let mut client_rx = client_bridge.subscribe();
    let mut embedded_rx = embedded_bridge.subscribe();

    client_bridge.dispatch(BridgeCommand::CreateInstanceWithOptions {
        name: "Shared Pixel".to_string(),
        identity: DevicePreset::Pixel8.build_identity(),
        auto_start: false,
        headless: false,
    });
    let created = wait_for_event(&mut client_rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. } if profile.name == "Shared Pixel" => {
            Some(profile)
        }
        _ => None,
    });

    embedded_bridge.dispatch(BridgeCommand::RefreshAll);
    let snapshot = wait_for_event(&mut embedded_rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::FleetSnapshot {
            profiles,
            ram_budget,
            ..
        } => Some((profiles, ram_budget)),
        _ => None,
    });
    assert_eq!(snapshot.0.len(), 1);
    assert_eq!(snapshot.0[0].id, created.id);
    assert!(
        snapshot.1.host_total_mb >= 1024,
        "expected real host RAM detection >= 1024 MB, got {}",
        snapshot.1.host_total_mb
    );

    client_bridge.shutdown();
    embedded_bridge.shutdown();
}

#[test]
fn full_lifecycle_create_start_capture_clone_delete_action_dispatch() {
    let tmp = TempDirGuard::new("lifecycle");
    let cfg = BootstrapConfig::isolated(tmp.path());
    let bridge = ControllerBridge::start(cfg, None).expect("start isolated bridge");
    let mut rx = bridge.subscribe();

    // 1. Empty workspace refresh does not crash and reports 0 instances.
    bridge.dispatch(BridgeCommand::RefreshAll);
    let initial_profiles = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::FleetSnapshot { profiles, .. } => Some(profiles),
        _ => None,
    });
    assert!(initial_profiles.is_empty());

    // 2. Create with Samsung Galaxy S24 preset (stopped initially).
    bridge.dispatch(BridgeCommand::CreateInstanceWithOptions {
        name: "QA Galaxy".to_string(),
        identity: DevicePreset::SamsungGalaxyS24.build_identity(),
        auto_start: false,
        headless: false,
    });
    let created: InstanceProfile = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. } if profile.name == "QA Galaxy" => {
            Some(profile)
        }
        _ => None,
    });
    assert_eq!(created.identity.model, "SM-S921B");
    assert_eq!(created.status, InstanceStatus::Stopped);

    // 3. Start instance -> becomes Running, materializes jailed build.prop, emits valid PNG frame.
    bridge.dispatch_fleet_action(FleetAction::StartInstance {
        id: created.id.clone(),
        headless: false,
    });
    let started = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. }
            if profile.id == created.id && profile.status == InstanceStatus::Running =>
        {
            Some(profile)
        }
        _ => None,
    });
    assert!(started.adb_port.is_some());
    let build_prop_path = started.rootfs_dir.join("system/build.prop");
    assert!(
        build_prop_path.exists(),
        "JailedVirtualFs must materialize /system/build.prop on start"
    );
    let build_prop = std::fs::read_to_string(&build_prop_path).expect("read build.prop");
    assert!(build_prop.contains("ro.product.model=SM-S921B"));

    // 4. Explicit screenshot capture -> valid PNG bytes & file saved under screenshots/.
    bridge.dispatch_player_action(PlayerAction::CaptureScreenshot(created.id.clone()));
    let mut captured_png: Option<Vec<u8>> = None;
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::FrameCaptured { id, png_bytes } if id == created.id => {
            captured_png = Some(png_bytes);
            None
        }
        BridgeEvent::Toast {
            kind: ToastKind::Success,
            title,
            ..
        } if title == "Screenshot captured" => Some(()),
        _ => None,
    });
    let png_bytes = captured_png.expect("expected FrameCaptured PNG bytes");
    assert!(png_bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
    let screenshot_files: Vec<_> = std::fs::read_dir(tmp.path().join("screenshots"))
        .expect("screenshots dir created")
        .flatten()
        .collect();
    assert_eq!(screenshot_files.len(), 1);

    // 5. Toggle Headless -> Headless, then back to Running.
    bridge.dispatch_fleet_action(FleetAction::ToggleHeadless {
        id: created.id.clone(),
        headless: true,
    });
    let headless_profile = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. }
            if profile.id == created.id && profile.status == InstanceStatus::Headless =>
        {
            Some(profile)
        }
        _ => None,
    });
    assert_eq!(headless_profile.status, InstanceStatus::Headless);

    bridge.dispatch_fleet_action(FleetAction::ToggleHeadless {
        id: created.id.clone(),
        headless: false,
    });
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. }
            if profile.id == created.id && profile.status == InstanceStatus::Running =>
        {
            Some(())
        }
        _ => None,
    });

    // 6. Clone instance (real APFS CoW on macOS) -> unique ID & unique identity.
    bridge.dispatch_fleet_action(FleetAction::CloneInstance {
        id: created.id.clone(),
        new_name: "QA Galaxy Clone".to_string(),
    });
    let cloned = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. } if profile.name == "QA Galaxy Clone" => {
            Some(profile)
        }
        _ => None,
    });
    assert_ne!(cloned.id, created.id);
    assert_ne!(cloned.identity.android_id, created.identity.android_id);
    assert_ne!(cloned.identity.serial, created.identity.serial);

    // 7. BatchStart & BatchStop
    bridge.dispatch_fleet_action(FleetAction::BatchStart(vec![
        created.id.clone(),
        cloned.id.clone(),
    ]));
    let after_batch_start = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::FleetSnapshot { profiles, .. }
            if profiles.len() == 2
                && profiles.iter().all(|p| p.status == InstanceStatus::Running) =>
        {
            Some(profiles)
        }
        _ => None,
    });
    assert_eq!(after_batch_start.len(), 2);

    bridge.dispatch_fleet_action(FleetAction::BatchStop(vec![
        created.id.clone(),
        cloned.id.clone(),
    ]));
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::FleetSnapshot { profiles, .. }
            if profiles.len() == 2
                && profiles.iter().all(|p| p.status == InstanceStatus::Stopped) =>
        {
            Some(())
        }
        _ => None,
    });

    // 8. Delete both instances cleanly.
    bridge.dispatch_fleet_action(FleetAction::DeleteInstance(created.id.clone()));
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceDeleted { id } if id == created.id => Some(()),
        _ => None,
    });

    bridge.dispatch_fleet_action(FleetAction::DeleteInstance(cloned.id.clone()));
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::FleetSnapshot { profiles, .. } if profiles.is_empty() => Some(()),
        _ => None,
    });

    bridge.shutdown();
}

#[test]
fn player_actions_full_instrumentation_snapshots_hooks_adb_and_recording() {
    let tmp = TempDirGuard::new("player-actions");
    let cfg = BootstrapConfig::isolated(tmp.path());
    let bridge = ControllerBridge::start(cfg, None).expect("start bridge");
    let mut rx = bridge.subscribe();

    bridge.dispatch(BridgeCommand::CreateInstanceWithOptions {
        name: "Dev Pixel".to_string(),
        identity: DevicePreset::Pixel8.build_identity(),
        auto_start: true,
        headless: false,
    });
    let inst = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. }
            if profile.name == "Dev Pixel" && profile.status == InstanceStatus::Running =>
        {
            Some(profile)
        }
        _ => None,
    });
    let id = inst.id.clone();

    // Network update
    let net = NetworkProfile {
        proxy_kind: ProxyKind::Socks5,
        proxy_host: Some("127.0.0.1".to_string()),
        proxy_port: Some(1080),
        mitm_enabled: true,
        ssl_pinning_bypass: true,
        latency_ms: 120,
        ..Default::default()
    };
    bridge.dispatch_player_action(PlayerAction::UpdateNetwork {
        id: id.clone(),
        profile: net.clone(),
    });
    let updated_net = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. }
            if profile.id == id && profile.network.mitm_enabled =>
        {
            Some(profile.network)
        }
        _ => None,
    });
    assert_eq!(updated_net.proxy_kind, ProxyKind::Socks5);
    assert_eq!(updated_net.latency_ms, 120);

    // GPS update
    let tokyo = GpsPoint {
        latitude: 35.6762,
        longitude: 139.6503,
        ..Default::default()
    };
    bridge.dispatch_player_action(PlayerAction::UpdateGps {
        id: id.clone(),
        gps: tokyo,
    });
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. }
            if profile.id == id && (profile.gps.latitude - 35.6762).abs() < 1e-4 =>
        {
            Some(())
        }
        _ => None,
    });

    // Sensors + Rotate
    let sensors = SensorState {
        battery_level: 42,
        battery_charging: false,
        ..Default::default()
    };
    bridge.dispatch_player_action(PlayerAction::UpdateSensors {
        id: id.clone(),
        sensors,
    });
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. }
            if profile.id == id && profile.sensors.battery_level == 42 =>
        {
            Some(())
        }
        _ => None,
    });

    bridge.dispatch_player_action(PlayerAction::Rotate {
        id: id.clone(),
        degrees: 90,
    });
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. }
            if profile.id == id && profile.sensors.orientation_deg == 90 =>
        {
            Some(())
        }
        _ => None,
    });

    // Identity update -> refreshes /system/build.prop on disk
    let pro_identity = DevicePreset::Pixel8Pro.build_identity();
    bridge.dispatch_player_action(PlayerAction::UpdateIdentity {
        id: id.clone(),
        identity: pro_identity,
    });
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. }
            if profile.id == id && profile.identity.model == "Pixel 8 Pro" =>
        {
            Some(())
        }
        _ => None,
    });
    let prop_text = std::fs::read_to_string(inst.rootfs_dir.join("system/build.prop"))
        .expect("read synced build.prop");
    assert!(prop_text.contains("ro.product.model=Pixel 8 Pro"));

    // Snapshots (Create -> Restore -> Delete)
    bridge.dispatch_player_action(PlayerAction::CreateSnapshot {
        id: id.clone(),
        name: "clean-login".to_string(),
    });
    let snaps = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::SnapshotsUpdated {
            id: sid,
            snapshots,
        } if sid == id && snapshots.len() == 1 => Some(snapshots),
        _ => None,
    });
    assert_eq!(snaps[0].name, "clean-login");
    #[cfg(target_os = "macos")]
    assert!(snaps[0].apfs_cow, "expected macOS APFS CoW snapshot");
    let snap_id = snaps[0].id.clone();

    bridge.dispatch_player_action(PlayerAction::RestoreSnapshot {
        id: id.clone(),
        snapshot_id: snap_id.clone(),
    });
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::Toast {
            kind: ToastKind::Success,
            title,
            ..
        } if title.contains("Restored snapshot") => Some(()),
        _ => None,
    });

    bridge.dispatch_player_action(PlayerAction::DeleteSnapshot {
        id: id.clone(),
        snapshot_id: snap_id,
    });
    let snaps_after = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::SnapshotsUpdated {
            id: sid,
            snapshots,
        } if sid == id && snapshots.is_empty() => Some(snapshots),
        _ => None,
    });
    assert!(snaps_after.is_empty());

    // UI Tree + TapUiNode + SendInput
    bridge.dispatch_player_action(PlayerAction::RefreshUiTree(id.clone()));
    let ui_tree = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::UiTreeUpdated { id: uid, tree } if uid == id => Some(tree),
        _ => None,
    });
    assert_eq!(ui_tree.class_name, "android.widget.FrameLayout");

    bridge.dispatch_player_action(PlayerAction::TapUiNode {
        id: id.clone(),
        x: 540.0,
        y: 1200.0,
    });
    bridge.dispatch_player_action(PlayerAction::SendInput {
        id: id.clone(),
        event: InputEvent::Back,
    });

    // Hooks (Add -> Toggle -> Remove)
    let hook = HookSpec {
        id: "hook-ssl-1".to_string(),
        class_name: "okhttp3.CertificatePinner".to_string(),
        method_name: "check".to_string(),
        descriptor: None,
        hook: HookKind::SslPinningBypass,
        enabled: true,
    };
    bridge.dispatch_player_action(PlayerAction::AddHook {
        id: id.clone(),
        hook,
    });
    let hooks = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::HooksUpdated { id: hid, hooks } if hid == id && hooks.len() == 1 => {
            Some(hooks)
        }
        _ => None,
    });
    assert!(hooks[0].enabled);

    bridge.dispatch_player_action(PlayerAction::ToggleHook {
        id: id.clone(),
        hook_id: "hook-ssl-1".to_string(),
        enabled: false,
    });
    let hooks_off = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::HooksUpdated { id: hid, hooks }
            if hid == id && hooks.first().map(|h| !h.enabled).unwrap_or(false) =>
        {
            Some(hooks)
        }
        _ => None,
    });
    assert!(!hooks_off[0].enabled);

    bridge.dispatch_player_action(PlayerAction::RemoveHook {
        id: id.clone(),
        hook_id: "hook-ssl-1".to_string(),
    });
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::HooksUpdated { id: hid, hooks } if hid == id && hooks.is_empty() => Some(()),
        _ => None,
    });

    // Virtual `su` privileged mode + ADB Shell command execution
    bridge.dispatch_player_action(PlayerAction::SetPrivileged {
        id: id.clone(),
        enabled: true,
    });
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. }
            if profile.id == id && profile.privileged_mode =>
        {
            Some(())
        }
        _ => None,
    });

    bridge.dispatch_player_action(PlayerAction::RunAdbShell {
        id: id.clone(),
        command: "id".to_string(),
    });
    let id_out = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::AdbShellOutput { id: aid, output } if aid == id => Some(output),
        _ => None,
    });
    assert!(
        id_out.contains("uid=0(root)"),
        "expected root uid in privileged mode, got: {id_out}"
    );

    // Media Recording start -> stop
    bridge.dispatch_player_action(PlayerAction::ToggleRecording {
        id: id.clone(),
        start: true,
    });
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::RecordingStateChanged {
            id: rid,
            recording: true,
        } if rid == id => Some(()),
        _ => None,
    });

    bridge.dispatch_player_action(PlayerAction::ToggleRecording {
        id: id.clone(),
        start: false,
    });
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::RecordingStateChanged {
            id: rid,
            recording: false,
        } if rid == id => Some(()),
        _ => None,
    });

    // Explicit RefreshLogs & RefreshHttp
    bridge.dispatch(BridgeCommand::RefreshLogs(id.clone()));
    let logs = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::LogcatUpdated { id: lid, entries } if lid == id && !entries.is_empty() => {
            Some(entries)
        }
        _ => None,
    });
    assert!(logs.iter().any(|e| e.tag == "ZydraWorker"));

    bridge.dispatch(BridgeCommand::RefreshHttp(id.clone()));
    wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::HttpTrafficUpdated { id: hid, .. } if hid == id => Some(()),
        _ => None,
    });

    bridge.shutdown();
}

#[test]
fn real_apk_install_arm32_rejection_and_error_propagation() {
    let tmp = TempDirGuard::new("apk-errors");
    let cfg = BootstrapConfig::isolated(tmp.path());
    let bridge = ControllerBridge::start(cfg, None).expect("start bridge");
    let mut rx = bridge.subscribe();

    // 1. Error propagation: deleting nonexistent instance emits Error toast cleanly.
    bridge.dispatch_fleet_action(FleetAction::DeleteInstance(InstanceId::from("zyd-missing")));
    let err_detail = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::Toast {
            kind: ToastKind::Error,
            detail,
            ..
        } => detail,
        _ => None,
    });
    assert!(err_detail.to_ascii_lowercase().contains("not found"));

    // 2. Error propagation: installing APK when 0 instances exist emits helpful Error toast.
    let valid_apk_path = tmp.path().join("demo.apk");
    let valid_bytes =
        build_minimal_test_apk("com.zydra.demo", "Zydra Demo", ".MainActivity", None)
            .expect("build minimal test apk");
    std::fs::write(&valid_apk_path, valid_bytes).expect("write demo apk");

    bridge.dispatch_fleet_action(FleetAction::InstallApk {
        target_instance: None,
        paths: vec![valid_apk_path.clone()],
    });
    let no_inst_err = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::Toast {
            kind: ToastKind::Error,
            title,
            ..
        } => Some(title),
        _ => None,
    });
    assert!(no_inst_err.contains("No instances"));

    // 3. Create a stopped instance, verify screenshot on stopped instance propagates Error toast.
    bridge.dispatch(BridgeCommand::CreateInstanceWithOptions {
        name: "Apk Target".to_string(),
        identity: DevicePreset::Pixel8.build_identity(),
        auto_start: false,
        headless: false,
    });
    let target = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. } if profile.name == "Apk Target" => {
            Some(profile)
        }
        _ => None,
    });

    bridge.dispatch_player_action(PlayerAction::CaptureScreenshot(target.id.clone()));
    let stopped_err = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::Toast {
            kind: ToastKind::Error,
            detail,
            ..
        } => detail,
        _ => None,
    });
    assert!(stopped_err.to_ascii_lowercase().contains("not running"));

    // 4. Real valid ARM64/pure-DEX APK installs cleanly via `ApkBundle::load_arm64`.
    bridge.dispatch_fleet_action(FleetAction::InstallApk {
        target_instance: Some(target.id.clone()),
        paths: vec![valid_apk_path],
    });
    let with_pkg = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. }
            if profile.id == target.id && !profile.installed_packages.is_empty() =>
        {
            Some(profile)
        }
        _ => None,
    });
    assert_eq!(with_pkg.installed_packages[0].package_name, "com.zydra.demo");
    assert_eq!(with_pkg.installed_packages[0].label, "Zydra Demo");

    // 5. Real ARM32-only APK is cleanly rejected by `ApkBundle::load_arm64` and surfaced as Error toast!
    let mut arm32_spec = TestApkSpec::minimal("com.legacy.arm32", "Legacy 32", ".Main");
    arm32_spec.native_libs = vec![(
        "armeabi-v7a".into(),
        "libold.so".into(),
        b"\x7fELF32".to_vec(),
    )];
    let arm32_bytes = build_test_apk(&arm32_spec).expect("build arm32 test apk");
    let arm32_path = tmp.path().join("legacy32.apk");
    std::fs::write(&arm32_path, arm32_bytes).expect("write arm32 apk");

    bridge.dispatch_fleet_action(FleetAction::InstallApk {
        target_instance: Some(target.id.clone()),
        paths: vec![arm32_path],
    });
    let arm32_err = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::Toast {
            kind: ToastKind::Error,
            detail,
            ..
        } => detail,
        _ => None,
    });
    assert!(
        arm32_err.contains("arm64-v8a"),
        "expected arm64-v8a error message, got: {arm32_err}"
    );

    // 6. Duplicate clone name propagates error cleanly.
    bridge.dispatch_fleet_action(FleetAction::CloneInstance {
        id: target.id.clone(),
        new_name: "Apk Target".to_string(),
    });
    let dup_err = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::Toast {
            kind: ToastKind::Error,
            detail,
            ..
        } => detail,
        _ => None,
    });
    assert!(dup_err.to_ascii_lowercase().contains("already exists"));

    bridge.shutdown();
}

#[test]
fn telemetry_poller_refreshes_metrics_frames_and_focused_player_logs() {
    let tmp = TempDirGuard::new("telemetry-poller");
    let cfg = BootstrapConfig::isolated(tmp.path());
    let bridge =
        ControllerBridge::start(cfg, Some(Duration::from_millis(80))).expect("start bridge");
    let mut rx = bridge.subscribe();

    bridge.dispatch(BridgeCommand::CreateInstanceWithOptions {
        name: "Polled Pixel".to_string(),
        identity: DevicePreset::OnePlus12.build_identity(),
        auto_start: true,
        headless: false,
    });
    let inst = wait_for_event(&mut rx, Duration::from_secs(3), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. } if profile.name == "Polled Pixel" => {
            Some(profile)
        }
        _ => None,
    });

    let tok = bridge.alloc_window_token();
    bridge.set_focused_player(tok, Some(inst.id.clone()));

    let mut saw_metrics = false;
    let mut saw_frame = false;
    let mut saw_logs = false;
    let deadline = Instant::now() + Duration::from_secs(3);

    while !(saw_metrics && saw_frame && saw_logs) {
        assert!(
            Instant::now() < deadline,
            "poller did not emit all expected events (metrics={saw_metrics}, frame={saw_frame}, logs={saw_logs})"
        );
        match rx.try_recv() {
            Ok(BridgeEvent::FleetSnapshot { metrics, .. }) => {
                if metrics
                    .iter()
                    .any(|(id, m)| id == &inst.id && m.rss_mb > 0.0 && m.fps > 0.0)
                {
                    saw_metrics = true;
                }
            }
            Ok(BridgeEvent::FrameCaptured { id, png_bytes }) if id == inst.id => {
                if png_bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
                    saw_frame = true;
                }
            }
            Ok(BridgeEvent::LogcatUpdated { id, entries }) if id == inst.id => {
                if !entries.is_empty() {
                    saw_logs = true;
                }
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }

    bridge.set_focused_player(tok, None);
    bridge.shutdown();
}

#[test]
fn create_modal_state_deduplicates_names_and_switches_presets() {
    let mut modal = CreateInstanceModalState::new(vec!["Pixel 8".to_string()]);
    assert_eq!(modal.name, "Pixel 8 2");
    assert_eq!(modal.preset, DevicePreset::Pixel8);

    modal.select_preset(DevicePreset::GenericTablet);
    assert_eq!(modal.name, "Generic Tablet 1200x1920");

    let (name, identity, auto_start, headless) = modal.build_payload();
    assert_eq!(name, "Generic Tablet 1200x1920");
    assert_eq!(identity.screen_width, 1200);
    assert_eq!(identity.screen_height, 1920);
    assert!(auto_start);
    assert!(!headless);
}

#[test]
fn settings_modal_storage_scan_and_palette_settings_commands() {
    use crate::command_palette::{CommandPaletteState, PaletteCommand};
    use crate::settings_modal::{SettingsModalState, SettingsTab};
    use zydra_theme::{Locale, LocalePreference, UiPreferences};

    let tmp = TempDirGuard::new("settings-scan");
    std::fs::create_dir_all(tmp.path().join("instances/inst-1")).unwrap();
    std::fs::create_dir_all(tmp.path().join("screenshots")).unwrap();
    std::fs::write(tmp.path().join("screenshots/frame.png"), vec![0u8; 4096]).unwrap();

    let modal = SettingsModalState::new(tmp.path().to_path_buf());
    assert_eq!(modal.active_tab, SettingsTab::General);
    assert_eq!(modal.storage.instances_count, 1);
    assert_eq!(modal.storage.screenshots_count, 1);
    assert!(modal.storage.total_bytes >= 4096);

    let mut palette = CommandPaletteState::new();
    palette.query = "settings".to_string();
    let items = palette.filtered_items(&[]);
    assert!(
        items
            .iter()
            .any(|item| item.command == PaletteCommand::OpenSettings),
        "expected OpenSettings in command palette"
    );

    // Every one of the 6 locales resolves cleanly and exposes non-empty translated tab titles.
    for lp in LocalePreference::ALL {
        let loc = lp.resolve();
        assert!(!loc.native_name().is_empty());
        for tab in SettingsTab::ALL {
            assert!(!tab.label(loc).is_empty());
        }
    }
    assert_eq!(LocalePreference::Vi.resolve(), Locale::Vi);

    let prefs = UiPreferences {
        locale: LocalePreference::Vi,
        default_ram_cap_mb: 384,
        api_bearer_token: "zyd_test_token".to_string(),
        ..UiPreferences::default()
    };
    let pref_path = tmp.path().join("ui.json");
    prefs.save_to(&pref_path).unwrap();
    let loaded = UiPreferences::load_from(&pref_path);
    assert_eq!(loaded.locale, LocalePreference::Vi);
    assert_eq!(loaded.default_ram_cap_mb, 384);
    assert_eq!(loaded.api_bearer_token, "zyd_test_token");
}

#[test]
fn embedded_desktop_worker_renders_real_inflated_apk_layout_and_full_res_png() {
    use zydra_apk::{
        ANDROID_NS_URI, ArscBuilder, AxmlAttribute, AxmlBuilder, AxmlElement, TestApkSpec,
        TypedValue, attr_ids, build_test_apk_with_arsc,
    };

    let tmp = TempDirGuard::new("embedded-real-apk");
    let cfg = BootstrapConfig::isolated(tmp.path());
    let bridge = ControllerBridge::start(cfg, None).expect("start bridge");
    let mut rx = bridge.subscribe();

    // 1. Create and start a Pixel 8 instance via the real embedded WorkerRuntime actor thread.
    bridge.dispatch(BridgeCommand::CreateInstanceWithOptions {
        name: "XML Desktop Phone".to_string(),
        identity: DevicePreset::Pixel8.build_identity(),
        auto_start: true,
        headless: false,
    });
    let inst = wait_for_event(&mut rx, Duration::from_secs(5), |ev| match ev {
        BridgeEvent::InstanceUpdated { profile, .. }
            if profile.name == "XML Desktop Phone"
                && profile.status == InstanceStatus::Running =>
        {
            Some(profile)
        }
        _ => None,
    });

    // 2. Build a real APK with binary AXML `res/layout/activity_main.xml` and a real PNG icon.
    let mut arsc = ArscBuilder::new("com.zydra.desktopxml");
    let app_name_id = arsc.add_string("app_name", "Desktop XML Demo");
    let headline_id = arsc.add_string("headline", "Giao diện thật từ APK");
    let cta_id = arsc.add_string("cta_text", "Bắt đầu");
    let _layout_id = arsc.add_layout("activity_main", "res/layout/activity_main.xml");
    let headline_view_id = arsc.add_id("desktop_headline");
    let cta_view_id = arsc.add_id("desktop_cta_btn");

    let mk_attr = |name: &str, res_id: u32, value: TypedValue| AxmlAttribute {
        namespace: Some(ANDROID_NS_URI.to_string()),
        name: name.to_string(),
        resource_id: Some(res_id),
        raw_value: value.as_str().map(str::to_string),
        value,
    };

    let mut root = AxmlElement::new("LinearLayout");
    root.attributes.push(mk_attr(
        "orientation",
        attr_ids::ORIENTATION,
        TypedValue::IntDec(1),
    ));
    let mut tv = AxmlElement::new("TextView");
    tv.attributes.push(mk_attr(
        "id",
        attr_ids::ID,
        TypedValue::Reference(headline_view_id),
    ));
    tv.attributes.push(mk_attr(
        "text",
        attr_ids::TEXT,
        TypedValue::Reference(headline_id),
    ));
    let mut btn = AxmlElement::new("Button");
    btn.attributes.push(mk_attr(
        "id",
        attr_ids::ID,
        TypedValue::Reference(cta_view_id),
    ));
    btn.attributes.push(mk_attr(
        "text",
        attr_ids::TEXT,
        TypedValue::Reference(cta_id),
    ));
    root.children.push(tv);
    root.children.push(btn);

    let mut spec = TestApkSpec::minimal(
        "com.zydra.desktopxml",
        "Desktop XML Demo",
        "com.zydra.desktopxml.MainActivity",
    );
    spec.layouts
        .push(("activity_main".to_string(), AxmlBuilder::new().encode(&root)));

    let apk_bytes =
        build_test_apk_with_arsc(&spec, arsc.build(), Some(app_name_id), None).expect("build apk");
    let apk_path = tmp.path().join("desktop_xml.apk");
    std::fs::write(&apk_path, apk_bytes).expect("write apk");

    // 3. Install & launch the APK through the real Desktop ControllerBridge.
    bridge.dispatch_fleet_action(FleetAction::InstallApk {
        target_instance: Some(inst.id.clone()),
        paths: vec![apk_path],
    });
    wait_for_event(&mut rx, Duration::from_secs(5), |ev| match ev {
        BridgeEvent::Toast {
            kind: ToastKind::Success,
            title,
            ..
        } if title.contains("Installed") => Some(()),
        _ => None,
    });

    bridge.dispatch_fleet_action(FleetAction::LaunchPackage {
        instance_id: inst.id.clone(),
        package_name: "com.zydra.desktopxml".to_string(),
    });

    // Wait for both full-resolution FrameCaptured and inflated UiTreeUpdated.
    let mut png_dims: Option<(u32, u32)> = None;
    let mut ui_xml: Option<String> = None;
    let deadline = Instant::now() + Duration::from_secs(6);
    while png_dims.is_none() || ui_xml.is_none() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for real APK frame ({png_dims:?}) and UI tree ({:?})",
            ui_xml.is_some()
        );
        match rx.try_recv() {
            Ok(BridgeEvent::FrameCaptured { id, png_bytes }) if id == inst.id => {
                if png_bytes.len() >= 24 && &png_bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
                    let w = u32::from_be_bytes([
                        png_bytes[16],
                        png_bytes[17],
                        png_bytes[18],
                        png_bytes[19],
                    ]);
                    let h = u32::from_be_bytes([
                        png_bytes[20],
                        png_bytes[21],
                        png_bytes[22],
                        png_bytes[23],
                    ]);
                    if w == 1080 && h == 2400 {
                        png_dims = Some((w, h));
                    }
                }
            }
            Ok(BridgeEvent::UiTreeUpdated { id, tree }) if id == inst.id => {
                let xml = tree.to_uiautomator_xml();
                if xml.contains("com.zydra.desktopxml:id/desktop_headline") {
                    ui_xml = Some(xml);
                }
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(15)),
        }
    }

    assert_eq!(png_dims, Some((1080, 2400)));
    let xml = ui_xml.unwrap();
    assert!(xml.contains("Giao diện thật từ APK"));
    assert!(xml.contains("com.zydra.desktopxml:id/desktop_cta_btn"));
    assert!(xml.contains("Bắt đầu"));

    bridge.shutdown();
}
