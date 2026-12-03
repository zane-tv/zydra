//! End-to-end integration tests for `zydra-worker` covering APK/DEX/VM/JIT/JDWP/UI/Render/Sandbox.

use base64::Engine as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::process::Command;
use zydra_abi::{DexEngine, DexValue, NetworkRouter, RenderBackend, VirtualFs};
use zydra_apk::{build_minimal_test_apk, build_test_apks, build_test_split_apk};
use zydra_dex::{AccessFlags, ClassBuilder, DexBuilder, Instruction, MethodBuilder};
use zydra_jdwp::protocol::{
    cmd_set, error_code, read_reply_packet, vm_cmd, JdwpCommandPacket, JdwpReader, JDWP_HANDSHAKE,
};
use zydra_proto::{WorkerCommand, WorkerEvent};
use zydra_types::{
    GpsPoint, HookKind, HookSpec, InputEvent, InstanceProfile, LaunchMode, NetworkProfile,
    SensorState, UiNode,
};
use zydra_worker::{
    run_ndjson_loop, WorkerRuntime, WorkerRuntimeConfig, AUTO_SSL_BYPASS_HOOK_ID,
};

struct TempWorkspace {
    root: PathBuf,
}

impl TempWorkspace {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "zydra_worker_e2e_{}_{}_{}",
            label,
            std::process::id(),
            seq
        ));
        fs::create_dir_all(&root).expect("create temp workspace");
        Self { root }
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Build a real DEX 035 binary using `zydra_dex::DexBuilder` with:
/// - `Lcom/zydra/calc/MainActivity;.compute(II)I` computing `(a + b) * 3 - 5`
/// - `Lcom/android/org/conscrypt/TrustManagerImpl;.verify()Z` returning `false` (to test SSL bypass)
fn build_arithmetic_and_tls_dex() -> Vec<u8> {
    let mut builder = DexBuilder::new();

    // compute(int a, int b) -> int:
    // Registers: v0..v4 (5 regs), ins: v3=a, v4=b
    // v0 = a + b
    // v1 = 3
    // v0 = v0 * v1
    // v2 = 5
    // v0 = v0 - v2
    // return v0
    let compute_insns = vec![
        Instruction::AddInt {
            dst: 0,
            lhs: 3,
            rhs: 4,
        },
        Instruction::Const4 { dst: 1, value: 3 },
        Instruction::MulInt {
            dst: 0,
            lhs: 0,
            rhs: 1,
        },
        Instruction::Const4 { dst: 2, value: 5 },
        Instruction::SubInt {
            dst: 0,
            lhs: 0,
            rhs: 2,
        },
        Instruction::Return { reg: 0 },
    ];
    let compute = MethodBuilder::new("compute", "I", &["I", "I"])
        .access_flags(AccessFlags::PUBLIC | AccessFlags::STATIC)
        .instructions(5, 2, 0, &compute_insns)
        .expect("encode compute method");

    builder.add_class(
        ClassBuilder::new("Lcom/zydra/calc/MainActivity;")
            .source_file("MainActivity.java")
            .direct_method(compute),
    );

    // TrustManagerImpl.verify() -> boolean returning false unless bypassed by SSL pinning hook.
    let verify_insns = vec![
        Instruction::Const4 { dst: 0, value: 0 },
        Instruction::Return { reg: 0 },
    ];
    let verify = MethodBuilder::new("verify", "Z", &[])
        .access_flags(AccessFlags::PUBLIC | AccessFlags::STATIC)
        .instructions(1, 0, 0, &verify_insns)
        .expect("encode verify method");

    builder.add_class(
        ClassBuilder::new("Lcom/android/org/conscrypt/TrustManagerImpl;")
            .source_file("TrustManagerImpl.java")
            .direct_method(verify),
    );

    builder.build()
}

fn find_ui_node<'a>(node: &'a UiNode, predicate: &impl Fn(&UiNode) -> bool) -> Option<&'a UiNode> {
    if predicate(node) {
        return Some(node);
    }
    for child in &node.children {
        if let Some(found) = find_ui_node(child, predicate) {
            return Some(found);
        }
    }
    None
}

fn parse_png_dimensions(png_bytes: &[u8]) -> (u32, u32) {
    assert!(
        png_bytes.len() > 24,
        "PNG payload too small: {} bytes",
        png_bytes.len()
    );
    assert_eq!(
        &png_bytes[0..8],
        b"\x89PNG\r\n\x1a\n",
        "invalid PNG signature"
    );
    assert_eq!(&png_bytes[12..16], b"IHDR", "missing PNG IHDR chunk");
    let width = u32::from_be_bytes([png_bytes[16], png_bytes[17], png_bytes[18], png_bytes[19]]);
    let height = u32::from_be_bytes([png_bytes[20], png_bytes[21], png_bytes[22], png_bytes[23]]);
    (width, height)
}

#[tokio::test]
async fn e2e_apk_install_launch_bytecode_png_uiautomator_input_ssl_jdwp_rss() {
    let ws = TempWorkspace::new("full_pipeline");
    let rootfs = ws.path().join("instances/inst-e2e/rootfs");
    let apk_path = ws.path().join("calc_test.apk");

    // 1. Build a real test APK with real arithmetic Dalvik bytecode.
    let dex_bytes = build_arithmetic_and_tls_dex();
    let apk_bytes = build_minimal_test_apk(
        "com.zydra.calc",
        "Zydra Calc",
        ".MainActivity",
        Some(&dex_bytes),
    )
    .expect("build minimal test APK");
    fs::write(&apk_path, &apk_bytes).expect("write test APK");

    // 2. Bootstrap WorkerRuntime (headless by default) and bind JDWP on ephemeral port.
    let profile = InstanceProfile::new("e2e-pixel8", rootfs);
    let expected_w = profile.identity.screen_width;
    let expected_h = profile.identity.screen_height;
    let config = WorkerRuntimeConfig::new(profile, true);
    let mut runtime = WorkerRuntime::new(config).expect("bootstrap WorkerRuntime");

    assert_eq!(
        runtime.vm().heap_limit_bytes(),
        (runtime.profile().limits.gc_heap_mb as usize) * 1024 * 1024
    );
    let jdwp_port = runtime.bind_jdwp(0).await.expect("bind JDWP port");
    assert!(jdwp_port > 0, "expected non-zero ephemeral JDWP port");

    // 3. Install APK via WorkerCommand::InstallApk.
    let install_events = runtime
        .handle_command(WorkerCommand::InstallApk {
            apk_path: apk_path.clone(),
        })
        .await
        .expect("InstallApk command");
    assert!(
        install_events
            .iter()
            .any(|e| matches!(e, WorkerEvent::Log { entry } if entry.message.contains("com.zydra.calc"))),
        "expected PackageManager install log event"
    );
    assert!(runtime.framework().packages.is_installed("com.zydra.calc"));
    assert_eq!(runtime.shims().installed_package_count().unwrap(), 1);
    let stored_dex = runtime
        .vfs()
        .read_file("/data/app/com.zydra.calc/dex/classes.dex")
        .expect("DEX copied into jailed VFS");
    assert_eq!(stored_dex, dex_bytes);

    // 4. Launch directly into installed APK in < 2000 ms.
    let wall_t0 = Instant::now();
    let launch_events = runtime
        .handle_command(WorkerCommand::Launch {
            mode: LaunchMode::DirectApk {
                package: "com.zydra.calc".to_string(),
                activity: None,
            },
        })
        .await
        .expect("Launch DirectApk");
    let wall_ms = wall_t0.elapsed().as_millis() as u64;
    assert_eq!(launch_events.len(), 1);
    match &launch_events[0] {
        WorkerEvent::Ready {
            boot_ms,
            surface,
            jdwp_port: reported_jdwp,
        } => {
            assert!(*boot_ms < 2_000, "boot_ms too slow: {boot_ms}ms");
            assert!(wall_ms < 2_000, "wall launch too slow: {wall_ms}ms");
            assert_eq!(surface.width, expected_w);
            assert_eq!(surface.height, expected_h);
            assert!(surface.headless);
            assert_eq!(*reported_jdwp, Some(jdwp_port));
        }
        other => panic!("expected WorkerEvent::Ready, got {other:?}"),
    }

    // 5. Execute the real arithmetic Dalvik bytecode loaded from the APK + verify Cranelift JIT!
    let val = runtime
        .invoke_method_auto(
            "Lcom/zydra/calc/MainActivity;",
            "compute",
            "(II)I",
            &[DexValue::Int(10), DexValue::Int(7)],
        )
        .expect("execute Dalvik compute(10, 7)");
    assert_eq!(val, DexValue::Int(46)); // (10 + 7) * 3 - 5 = 46

    runtime.vm_mut().set_jit_threshold(3);
    for i in 0..4 {
        let out = runtime
            .invoke_method_auto(
                "Lcom/zydra/calc/MainActivity;",
                "compute",
                "(II)I",
                &[DexValue::Int(i), DexValue::Int(5)],
            )
            .expect("warm up compute");
        assert_eq!(out, DexValue::Int((i + 5) * 3 - 5));
    }
    assert!(
        runtime.jit().compiled_count() >= 1,
        "expected hot arithmetic method to promote to Cranelift ARM64 JIT"
    );
    let jit_val = runtime
        .invoke_method_auto(
            "Lcom/zydra/calc/MainActivity;",
            "compute",
            "(II)I",
            &[DexValue::Int(20), DexValue::Int(5)],
        )
        .expect("execute JIT compute(20, 5)");
    assert_eq!(jit_val, DexValue::Int(70));

    // 6. Verify real TCP JDWP attachment & AllClasses reporting our APK class.
    {
        let mut client = TcpStream::connect(("127.0.0.1", jdwp_port))
            .await
            .expect("connect to JDWP server");
        client
            .write_all(JDWP_HANDSHAKE)
            .await
            .expect("send JDWP handshake");
        let mut hs_reply = [0u8; 14];
        client
            .read_exact(&mut hs_reply)
            .await
            .expect("read JDWP handshake");
        assert_eq!(&hs_reply, JDWP_HANDSHAKE);

        let cmd = JdwpCommandPacket {
            id: 1,
            flags: 0,
            command_set: cmd_set::VIRTUAL_MACHINE,
            command: vm_cmd::ALL_CLASSES,
            data: Vec::new(),
        };
        client.write_all(&cmd.encode()).await.expect("send AllClasses");
        client.flush().await.expect("flush JDWP");
        let reply = read_reply_packet(&mut client)
            .await
            .expect("read AllClasses reply");
        assert_eq!(reply.error_code, error_code::NONE);
        let mut r = JdwpReader::new(&reply.data);
        let count = r.read_i32().expect("class count");
        assert!(count >= 2, "expected >= 2 JDWP classes, got {count}");
        let mut signatures = Vec::new();
        for _ in 0..count {
            let _tag = r.read_u8().unwrap();
            let _type_id = r.read_u64().unwrap();
            signatures.push(r.read_string().unwrap());
            let _status = r.read_i32().unwrap();
        }
        assert!(
            signatures.contains(&"Lcom/zydra/calc/MainActivity;".to_string()),
            "expected MainActivity in JDWP AllClasses: {signatures:?}"
        );
    }

    // 7. Capture valid PNG screenshot via WorkerCommand::CapturePng.
    let png_events = runtime
        .handle_command(WorkerCommand::CapturePng)
        .await
        .expect("CapturePng");
    assert_eq!(png_events.len(), 1);
    match &png_events[0] {
        WorkerEvent::PngCaptured {
            width,
            height,
            png_base64,
        } => {
            assert_eq!((*width, *height), (expected_w, expected_h));
            let png_bytes = base64::engine::general_purpose::STANDARD
                .decode(png_base64)
                .expect("valid base64 PNG");
            let (pw, ph) = parse_png_dimensions(&png_bytes);
            assert_eq!((pw, ph), (expected_w, expected_h));
        }
        other => panic!("expected WorkerEvent::PngCaptured, got {other:?}"),
    }

    // 8. Dump valid uiautomator XML via WorkerCommand::DumpUiTree.
    let tree_events = runtime
        .handle_command(WorkerCommand::DumpUiTree)
        .await
        .expect("DumpUiTree");
    assert_eq!(tree_events.len(), 1);
    let ui_root = match &tree_events[0] {
        WorkerEvent::UiTree { root } => root.clone(),
        other => panic!("expected WorkerEvent::UiTree, got {other:?}"),
    };
    let xml = ui_root.to_uiautomator_xml();
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
    assert!(xml.contains("<hierarchy rotation=\"0\">"));
    assert!(xml.contains("Zydra Calc"));
    assert!(xml.contains("com.zydra.calc:id/activity_primary_btn"));

    // 9. Send Tap input onto the exact button bounds and verify FrameReady + UI mutation.
    let btn = find_ui_node(&ui_root, &|n| {
        n.resource_id == "com.zydra.calc:id/activity_primary_btn"
    })
    .expect("primary action button present in UI tree");
    assert!(btn.clickable);
    let prev_gen = runtime.renderer().surface_descriptor().generation;
    let tap_x = ((btn.bounds.left + btn.bounds.right) / 2) as f32;
    let tap_y = ((btn.bounds.top + btn.bounds.bottom) / 2) as f32;

    let tap_events = runtime
        .handle_command(WorkerCommand::SendInput {
            event: InputEvent::Tap { x: tap_x, y: tap_y },
        })
        .await
        .expect("SendInput Tap");
    assert_eq!(tap_events.len(), 1);
    match &tap_events[0] {
        WorkerEvent::FrameReady { surface } => {
            assert!(
                surface.generation > prev_gen,
                "expected surface generation to advance after Tap"
            );
        }
        other => panic!("expected WorkerEvent::FrameReady, got {other:?}"),
    }
    assert_eq!(runtime.tap_count(), 1);

    // 10. Update GPS, Sensors, and Network (toggling ssl_pinning_bypass ON then OFF).
    let tokyo = GpsPoint {
        latitude: 35.6762,
        longitude: 139.6503,
        altitude_m: 40.0,
        speed_mps: 1.5,
        bearing_deg: 90.0,
        accuracy_m: 3.0,
    };
    runtime
        .handle_command(WorkerCommand::UpdateGps { gps: tokyo })
        .await
        .expect("UpdateGps");
    assert!((runtime.device().current_gps().latitude - 35.6762).abs() < 1e-6);
    assert!((runtime.gms().location.current_gps().longitude - 139.6503).abs() < 1e-6);

    let custom_sensors = SensorState {
        battery_level: 64,
        battery_charging: false,
        battery_temp_c: 31.0,
        accelerometer: [0.1, 9.7, 0.2],
        gyroscope: [0.0, 0.0, 0.0],
        orientation_deg: 0,
    };
    runtime
        .handle_command(WorkerCommand::UpdateSensors {
            sensors: custom_sensors,
        })
        .await
        .expect("UpdateSensors");
    assert_eq!(runtime.device().sensors().state().battery_level, 64);

    // Baseline: TrustManagerImpl.verify() returns 0 (false in Dalvik) before ssl_pinning_bypass is enabled.
    let before_bypass = runtime
        .vm_mut()
        .invoke_method(
            "Lcom/android/org/conscrypt/TrustManagerImpl;",
            "verify",
            "()Z",
            &[],
        )
        .expect("invoke TrustManagerImpl.verify before bypass");
    assert_eq!(before_bypass, DexValue::Int(0));

    let mut net = NetworkProfile {
        ssl_pinning_bypass: true,
        mitm_enabled: true,
        ..NetworkProfile::default()
    };
    runtime
        .handle_command(WorkerCommand::UpdateNetwork {
            network: net.clone(),
        })
        .await
        .expect("UpdateNetwork ssl_pinning_bypass=true");
    assert!(runtime.network().ssl_pinning_bypass_enabled());
    assert!(runtime
        .vm()
        .list_hooks()
        .iter()
        .any(|h| h.id == AUTO_SSL_BYPASS_HOOK_ID && h.hook == HookKind::SslPinningBypass));

    let during_bypass = runtime
        .vm_mut()
        .invoke_method(
            "Lcom/android/org/conscrypt/TrustManagerImpl;",
            "verify",
            "()Z",
            &[],
        )
        .expect("invoke TrustManagerImpl.verify with ssl_pinning_bypass");
    assert_eq!(during_bypass, DexValue::Bool(true));

    // Disable ssl_pinning_bypass -> auto hook removed -> returns false again.
    net.ssl_pinning_bypass = false;
    runtime
        .handle_command(WorkerCommand::UpdateNetwork { network: net })
        .await
        .expect("UpdateNetwork ssl_pinning_bypass=false");
    assert!(!runtime
        .vm()
        .list_hooks()
        .iter()
        .any(|h| h.id == AUTO_SSL_BYPASS_HOOK_ID));
    let after_bypass = runtime
        .vm_mut()
        .invoke_method(
            "Lcom/android/org/conscrypt/TrustManagerImpl;",
            "verify",
            "()Z",
            &[],
        )
        .expect("invoke TrustManagerImpl.verify after disabling bypass");
    assert_eq!(after_bypass, DexValue::Int(0));

    // 11. AddHook, RemoveHook, SetPrivileged, and SetHeadless toggling.
    runtime
        .handle_command(WorkerCommand::AddHook {
            hook: HookSpec {
                id: "override-compute".to_string(),
                class_name: "com.zydra.calc.MainActivity".to_string(),
                method_name: "compute".to_string(),
                descriptor: Some("(II)I".to_string()),
                hook: HookKind::ReturnInt { value: 999 },
                enabled: true,
            },
        })
        .await
        .expect("AddHook");
    assert_eq!(
        runtime
            .invoke_method_auto(
                "Lcom/zydra/calc/MainActivity;",
                "compute",
                "(II)I",
                &[DexValue::Int(10), DexValue::Int(7)],
            )
            .expect("hooked compute"),
        DexValue::Int(999)
    );
    runtime
        .handle_command(WorkerCommand::RemoveHook {
            hook_id: "override-compute".to_string(),
        })
        .await
        .expect("RemoveHook");
    assert_eq!(
        runtime
            .invoke_method_auto(
                "Lcom/zydra/calc/MainActivity;",
                "compute",
                "(II)I",
                &[DexValue::Int(10), DexValue::Int(7)],
            )
            .expect("unhooked compute"),
        DexValue::Int(46)
    );

    runtime
        .handle_command(WorkerCommand::SetPrivileged { enabled: true })
        .await
        .expect("SetPrivileged");
    assert!(runtime.privileged_mode());
    assert_eq!(
        runtime.bionic().get_system_property("ro.zydra.privileged"),
        Some("1".to_string())
    );

    runtime
        .handle_command(WorkerCommand::SetHeadless { headless: false })
        .await
        .expect("SetHeadless false");
    assert!(!runtime.renderer().is_headless());
    runtime
        .handle_command(WorkerCommand::SetHeadless { headless: true })
        .await
        .expect("SetHeadless true");
    assert!(runtime.renderer().is_headless());
    assert!(!runtime.renderer().has_gpu_context());
    assert!(!runtime.renderer().has_software_pixmap());
    assert_eq!(runtime.renderer().surface_descriptor().io_surface_id, None);

    // 12. GetMetrics -> verify real RSS < 500 MB and valid telemetry.
    let metrics_events = runtime
        .handle_command(WorkerCommand::GetMetrics)
        .await
        .expect("GetMetrics");
    assert_eq!(metrics_events.len(), 1);
    match &metrics_events[0] {
        WorkerEvent::Metrics { metrics } => {
            assert_eq!(metrics.pid, Some(std::process::id()));
            assert!(metrics.rss_mb > 0.0, "expected positive RSS");
            assert!(
                metrics.rss_mb < 500.0,
                "RSS exceeded 500 MB target: {:.2} MB",
                metrics.rss_mb
            );
            assert!(metrics.boot_ms < 2_000);
            assert!(metrics.frame_count > 0);
        }
        other => panic!("expected WorkerEvent::Metrics, got {other:?}"),
    }

    // 13. Shutdown cleanly closes JDWP server.
    let shutdown_events = runtime
        .handle_command(WorkerCommand::Shutdown)
        .await
        .expect("Shutdown");
    assert!(matches!(
        shutdown_events.as_slice(),
        [WorkerEvent::Exited { code: 0 }]
    ));
    assert!(runtime.is_shut_down());
    assert_eq!(runtime.jdwp_port(), None);
}

#[tokio::test]
async fn e2e_mini_launcher_split_apks_and_tap_to_launch_navigation() {
    let ws = TempWorkspace::new("mini_launcher");
    let rootfs = ws.path().join("instances/inst-ml/rootfs");
    let apks_path = ws.path().join("split_demo.apks");

    let base_apk = build_minimal_test_apk("com.zydra.notes", "Zydra Notes", ".NotesActivity", None)
        .expect("build base apk");
    let asset_split = build_test_split_apk(
        "com.zydra.notes",
        "config.assets",
        &[],
        &[("notes/welcome.txt", b"Hello from split APK")],
    )
    .expect("build split apk");
    let apks_bytes = build_test_apks(&base_apk, &[("config-assets.apk", &asset_split)])
        .expect("build .apks");
    fs::write(&apks_path, &apks_bytes).expect("write .apks");

    let profile = InstanceProfile::new("mini-launcher-inst", rootfs);
    let mut runtime =
        WorkerRuntime::new(WorkerRuntimeConfig::new(profile, true)).expect("bootstrap runtime");

    runtime
        .handle_command(WorkerCommand::Launch {
            mode: LaunchMode::MiniLauncher,
        })
        .await
        .expect("Launch MiniLauncher");

    let install_evts = runtime
        .handle_command(WorkerCommand::InstallApk {
            apk_path: apks_path,
        })
        .await
        .expect("Install .apks");
    // MiniLauncher is active, so InstallApk updates it and emits FrameReady too!
    assert!(install_evts
        .iter()
        .any(|e| matches!(e, WorkerEvent::FrameReady { .. })));

    let asset = runtime
        .vfs()
        .read_file("/data/app/com.zydra.notes/assets/notes/welcome.txt")
        .expect("split APK asset unpacked into VFS");
    assert_eq!(asset, b"Hello from split APK");

    // Dump MiniLauncher UI tree, locate the "Zydra Notes" app tile, and tap its center!
    let evts = runtime
        .handle_command(WorkerCommand::DumpUiTree)
        .await
        .expect("DumpUiTree");
    let root = match &evts[0] {
        WorkerEvent::UiTree { root } => root,
        other => panic!("expected UiTree, got {other:?}"),
    };
    let tile = find_ui_node(root, &|n| n.text == "Zydra Notes").expect("Zydra Notes tile");
    let cx = ((tile.bounds.left + tile.bounds.right) / 2) as f32;
    let cy = ((tile.bounds.top + tile.bounds.bottom) / 2) as f32;

    runtime
        .handle_command(WorkerCommand::SendInput {
            event: InputEvent::Tap { x: cx, y: cy },
        })
        .await
        .expect("Tap launcher tile");
    assert_eq!(runtime.active_package(), "com.zydra.notes");

    // Press Back -> returns cleanly to MiniLauncher.
    runtime
        .handle_command(WorkerCommand::SendInput {
            event: InputEvent::Back,
        })
        .await
        .expect("SendInput Back");
    assert_eq!(runtime.active_package(), "dev.zydra.minilauncher");
}

#[tokio::test]
async fn e2e_ndjson_loop_and_real_worker_binary_subprocess() {
    let ws = TempWorkspace::new("subprocess");
    let inst_dir = ws.path().join("instances/zyd-subproc");
    let rootfs = inst_dir.join("rootfs");
    let profile_path = inst_dir.join("profile.json");
    fs::create_dir_all(&rootfs).expect("create rootfs");

    let mut profile = InstanceProfile::new("subproc-test", rootfs.clone());
    profile.id = zydra_types::InstanceId::from("zyd-subproc");
    fs::write(&profile_path, serde_json::to_vec_pretty(&profile).unwrap())
        .expect("write profile.json");

    // 1. Direct in-memory NDJSON protocol loop test (including error recovery).
    {
        let mut rt = WorkerRuntime::new(WorkerRuntimeConfig::new(profile.clone(), true))
            .expect("bootstrap runtime");
        let input = [
            "{invalid json}\n",
            &format!(
                "{}\n",
                serde_json::to_string(&WorkerCommand::Launch {
                    mode: LaunchMode::MiniLauncher
                })
                .unwrap()
            ),
            &format!(
                "{}\n",
                serde_json::to_string(&WorkerCommand::GetMetrics).unwrap()
            ),
            &format!(
                "{}\n",
                serde_json::to_string(&WorkerCommand::Shutdown).unwrap()
            ),
        ]
        .concat();

        let mut output = Vec::new();
        run_ndjson_loop(&mut rt, BufReader::new(input.as_bytes()), &mut output)
            .await
            .expect("run_ndjson_loop");

        let out_str = String::from_utf8(output).expect("utf8 output");
        let events: Vec<WorkerEvent> = out_str
            .lines()
            .map(|l| serde_json::from_str::<WorkerEvent>(l).expect("valid WorkerEvent JSON"))
            .collect();
        assert_eq!(events.len(), 4);
        assert!(matches!(events[0], WorkerEvent::Error { .. }));
        assert!(matches!(events[1], WorkerEvent::Ready { .. }));
        assert!(matches!(events[2], WorkerEvent::Metrics { .. }));
        assert!(matches!(events[3], WorkerEvent::Exited { code: 0 }));
    }

    // 2. Spawn the real compiled `zydra-worker` binary (with `--sandbox` on macOS!).
    let bin_path = env!("CARGO_BIN_EXE_zydra-worker");
    let mut cmd = Command::new(bin_path);
    cmd.arg("--instance-id")
        .arg("zyd-subproc")
        .arg("--profile")
        .arg(&profile_path)
        .arg("--rootfs")
        .arg(&rootfs)
        .arg("--headless")
        .arg("--jdwp-port")
        .arg("0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "macos")]
    cmd.arg("--sandbox");

    let mut child = cmd.spawn().expect("spawn zydra-worker binary");
    let mut stdin = child.stdin.take().expect("child stdin");
    let stdout = child.stdout.take().expect("child stdout");
    let mut stdout_lines = BufReader::new(stdout).lines();

    // Send Launch -> expect Ready with bound JDWP port and < 2000ms boot.
    let launch_cmd = serde_json::to_string(&WorkerCommand::Launch {
        mode: LaunchMode::MiniLauncher,
    })
    .unwrap();
    stdin
        .write_all(format!("{launch_cmd}\n").as_bytes())
        .await
        .expect("write Launch");
    stdin.flush().await.expect("flush Launch");

    let ready_line = stdout_lines
        .next_line()
        .await
        .expect("read Ready line")
        .expect("non-EOF Ready line");
    let ready_evt: WorkerEvent = serde_json::from_str(&ready_line).expect("parse Ready event");
    match ready_evt {
        WorkerEvent::Ready {
            boot_ms,
            surface,
            jdwp_port,
        } => {
            assert!(boot_ms < 2_000, "subprocess boot_ms too slow: {boot_ms}");
            assert!(surface.headless);
            assert!(jdwp_port.unwrap_or(0) > 0, "expected bound JDWP port");
        }
        other => panic!("expected Ready from subprocess, got {other:?}"),
    }

    // Send GetMetrics -> expect real RSS < 500 MB.
    let metrics_cmd = serde_json::to_string(&WorkerCommand::GetMetrics).unwrap();
    stdin
        .write_all(format!("{metrics_cmd}\n").as_bytes())
        .await
        .expect("write GetMetrics");
    stdin.flush().await.expect("flush GetMetrics");

    let metrics_line = stdout_lines
        .next_line()
        .await
        .expect("read Metrics line")
        .expect("non-EOF Metrics line");
    let metrics_evt: WorkerEvent =
        serde_json::from_str(&metrics_line).expect("parse Metrics event");
    match metrics_evt {
        WorkerEvent::Metrics { metrics } => {
            assert!(metrics.pid.unwrap_or(0) > 0);
            assert!(metrics.rss_mb > 0.0 && metrics.rss_mb < 500.0);
        }
        other => panic!("expected Metrics from subprocess, got {other:?}"),
    }

    // Send Shutdown -> expect Exited { code: 0 } and clean process exit 0.
    let shutdown_cmd = serde_json::to_string(&WorkerCommand::Shutdown).unwrap();
    stdin
        .write_all(format!("{shutdown_cmd}\n").as_bytes())
        .await
        .expect("write Shutdown");
    stdin.flush().await.expect("flush Shutdown");

    let exit_line = stdout_lines
        .next_line()
        .await
        .expect("read Exited line")
        .expect("non-EOF Exited line");
    let exit_evt: WorkerEvent = serde_json::from_str(&exit_line).expect("parse Exited event");
    assert!(matches!(exit_evt, WorkerEvent::Exited { code: 0 }));

    let status = child.wait().await.expect("wait for zydra-worker exit");
    assert!(
        status.success(),
        "zydra-worker exited with non-zero status: {status}"
    );
}

/// Build a minimal valid 64-bit little-endian ARM64 `ET_DYN` ELF shared library exporting
/// `zydra_native_entry` (consisting of `mov w0, #42; ret` in AArch64 machine code).
fn build_minimal_arm64_so() -> Vec<u8> {
    const SEG0_FILESZ: usize = 0x0600;
    const CODE_OFF: usize = 0x0200;
    const HASH_OFF: usize = 0x0300;
    const DYNSYM_OFF: usize = 0x0340;
    const DYNSTR_OFF: usize = 0x0400;

    const SEG1_OFF: usize = 0x4000;
    const DYNAMIC_OFF: usize = 0x4000;
    const SEG1_FILESZ: usize = 0x0200;

    let mut buf = vec![0u8; SEG1_OFF + SEG1_FILESZ];

    let w16 = |b: &mut [u8], off: usize, v: u16| b[off..off + 2].copy_from_slice(&v.to_le_bytes());
    let w32 = |b: &mut [u8], off: usize, v: u32| b[off..off + 4].copy_from_slice(&v.to_le_bytes());
    let w64 = |b: &mut [u8], off: usize, v: u64| b[off..off + 8].copy_from_slice(&v.to_le_bytes());

    // ELF64 header
    buf[0..4].copy_from_slice(b"\x7fELF");
    buf[4] = 2; // ELFCLASS64
    buf[5] = 1; // ELFDATA2LSB
    buf[6] = 1; // EV_CURRENT
    w16(&mut buf, 16, 3); // ET_DYN
    w16(&mut buf, 18, 183); // EM_AARCH64
    w32(&mut buf, 20, 1); // EV_CURRENT
    w64(&mut buf, 24, CODE_OFF as u64);
    w64(&mut buf, 32, 64); // e_phoff
    w16(&mut buf, 52, 64); // e_ehsize
    w16(&mut buf, 54, 56); // e_phentsize
    w16(&mut buf, 56, 3); // e_phnum (2 PT_LOAD + 1 PT_DYNAMIC)
    w16(&mut buf, 58, 64); // e_shentsize

    let write_phdr = |b: &mut [u8],
                      idx: usize,
                      p_type: u32,
                      p_flags: u32,
                      p_offset: u64,
                      p_vaddr: u64,
                      p_filesz: u64,
                      p_memsz: u64,
                      p_align: u64| {
        let off = 64 + idx * 56;
        w32(b, off, p_type);
        w32(b, off + 4, p_flags);
        w64(b, off + 8, p_offset);
        w64(b, off + 16, p_vaddr);
        w64(b, off + 24, p_vaddr);
        w64(b, off + 32, p_filesz);
        w64(b, off + 40, p_memsz);
        w64(b, off + 48, p_align);
    };

    // PT_LOAD #0: RX
    write_phdr(
        &mut buf,
        0,
        1, // PT_LOAD
        5, // PF_R | PF_X
        0,
        0,
        SEG0_FILESZ as u64,
        SEG0_FILESZ as u64,
        0x4000,
    );
    // PT_LOAD #1: RW
    write_phdr(
        &mut buf,
        1,
        1, // PT_LOAD
        6, // PF_R | PF_W
        SEG1_OFF as u64,
        SEG1_OFF as u64,
        SEG1_FILESZ as u64,
        SEG1_FILESZ as u64,
        0x4000,
    );
    // PT_DYNAMIC
    write_phdr(
        &mut buf,
        2,
        2, // PT_DYNAMIC
        6,
        DYNAMIC_OFF as u64,
        DYNAMIC_OFF as u64,
        112,
        112,
        8,
    );

    // AArch64 instructions at CODE_OFF: `mov w0, #42` (0x5280_0540), `ret` (0xd65f_03c0)
    w32(&mut buf, CODE_OFF, 0x5280_0540);
    w32(&mut buf, CODE_OFF + 4, 0xd65f_03c0);

    // .dynstr: "\0zydra_native_entry\0libc.so\0"
    let sym_name_off = 1usize;
    let sym_name = b"zydra_native_entry\0";
    let needed_off = sym_name_off + sym_name.len();
    let needed = b"libc.so\0";
    buf[DYNSTR_OFF + sym_name_off..DYNSTR_OFF + sym_name_off + sym_name.len()]
        .copy_from_slice(sym_name);
    buf[DYNSTR_OFF + needed_off..DYNSTR_OFF + needed_off + needed.len()].copy_from_slice(needed);
    let strsz = (needed_off + needed.len()) as u64;

    // SYSV DT_HASH table: nbucket=1, nchain=2, bucket[0]=1, chain[0]=0, chain[1]=0
    w32(&mut buf, HASH_OFF, 1);
    w32(&mut buf, HASH_OFF + 4, 2);
    w32(&mut buf, HASH_OFF + 8, 1);
    w32(&mut buf, HASH_OFF + 12, 0);
    w32(&mut buf, HASH_OFF + 16, 0);

    // .dynsym: symbol 0 = STN_UNDEF (24 zero bytes), symbol 1 = zydra_native_entry
    let s1 = DYNSYM_OFF + 24;
    w32(&mut buf, s1, sym_name_off as u32); // st_name
    buf[s1 + 4] = (1 << 4) | 2; // STB_GLOBAL | STT_FUNC
    buf[s1 + 5] = 0;
    w16(&mut buf, s1 + 6, 1); // st_shndx != SHN_UNDEF
    w64(&mut buf, s1 + 8, CODE_OFF as u64); // st_value
    w64(&mut buf, s1 + 16, 8); // st_size

    // PT_DYNAMIC entries
    let dyn_entries: [(u64, u64); 7] = [
        (1, needed_off as u64), // DT_NEEDED ("libc.so")
        (4, HASH_OFF as u64),   // DT_HASH
        (5, DYNSTR_OFF as u64), // DT_STRTAB
        (6, DYNSYM_OFF as u64), // DT_SYMTAB
        (10, strsz),            // DT_STRSZ
        (11, 24),               // DT_SYMENT
        (0, 0),                 // DT_NULL
    ];
    for (i, (tag, val)) in dyn_entries.iter().enumerate() {
        let off = DYNAMIC_OFF + i * 16;
        w64(&mut buf, off, *tag);
        w64(&mut buf, off + 8, *val);
    }

    buf
}

#[tokio::test]
async fn e2e_native_arm64_elf_bridges_gles_webview_and_prestaged_apk() {
    use zydra_abi::{ElfLoader, MediaController};
    use zydra_apk::{build_test_apk, TestApkSpec};
    use zydra_render_gles::gl;

    let ws = TempWorkspace::new("native_elf_bridges");
    let rootfs = ws.path().join("instances/inst-native/rootfs");

    // Build an APK containing BOTH real arithmetic DEX and a real ARM64 ET_DYN `.so` library.
    let mut spec = TestApkSpec::minimal("com.zydra.native", "Zydra Native", ".NativeActivity");
    spec.dex_files = vec![("classes.dex".to_string(), build_arithmetic_and_tls_dex())];
    spec.native_libs = vec![(
        "arm64-v8a".to_string(),
        "libzydra_demo.so".to_string(),
        build_minimal_arm64_so(),
    )];
    let apk_bytes = build_test_apk(&spec).expect("build native arm64 APK");

    // Pre-stage `base.apk` inside rootfs/data/app/<pkg>/base.apk (the exact daemon install path)
    // and register the package on the initial profile BEFORE worker boot.
    let app_dir = rootfs.join("data/app/com.zydra.native");
    fs::create_dir_all(&app_dir).expect("create app_dir");
    fs::write(app_dir.join("base.apk"), &apk_bytes).expect("write pre-staged base.apk");

    let bundle = zydra_apk::ApkBundle::from_bytes_arm64(&apk_bytes, Some("base.apk"))
        .expect("parse native APK");
    let mut profile = InstanceProfile::new("native-inst", rootfs);
    profile
        .installed_packages
        .push(bundle.to_installed_package(PathBuf::from("/data/app/com.zydra.native")));

    let mut runtime =
        WorkerRuntime::new(WorkerRuntimeConfig::new(profile, true)).expect("bootstrap runtime");

    // Launch DirectApk -> auto-unpacks pre-staged base.apk, verifies DEX, loads ARM64 `.so`!
    runtime
        .handle_command(WorkerCommand::Launch {
            mode: LaunchMode::DirectApk {
                package: "com.zydra.native".to_string(),
                activity: None,
            },
        })
        .await
        .expect("Launch pre-staged native APK");

    assert!(runtime
        .elf_loader()
        .loaded_libraries()
        .contains(&"libzydra_demo.so".to_string()));
    assert!(
        runtime
            .elf_loader()
            .resolve_symbol(Some("libzydra_demo.so"), "zydra_native_entry")
            .is_some(),
        "expected exported ARM64 ELF symbol"
    );
    assert!(
        runtime
            .elf_loader()
            .resolve_symbol(Some("libc.so"), "__system_property_get")
            .is_some(),
        "expected Bionic symbol resolution via Arm64ElfLoader"
    );

    // Exercise VM framework, GMS, and pure-Rust native shim bridges.
    let log_len = runtime
        .vm_mut()
        .invoke_method(
            "Landroid/util/Log;",
            "i",
            "(Ljava/lang/String;Ljava/lang/String;)I",
            &[
                DexValue::String("ZydraTest".into()),
                DexValue::String("native bridge ok".into()),
            ],
        )
        .expect("android.util.Log.i");
    assert_eq!(log_len, DexValue::Int(16));

    let model = runtime
        .vm_mut()
        .invoke_method(
            "Landroid/os/SystemProperties;",
            "get",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[DexValue::String("ro.product.model".into())],
        )
        .expect("SystemProperties.get");
    assert_eq!(model, DexValue::String("Pixel 8".into()));

    let gms_ok = runtime
        .vm_mut()
        .invoke_method(
            "Lcom/google/android/gms/common/GoogleApiAvailability;",
            "isGooglePlayServicesAvailable",
            "()I",
            &[],
        )
        .expect("GoogleApiAvailability");
    assert_eq!(gms_ok, DexValue::Int(0));

    let sha = runtime
        .vm_mut()
        .invoke_method(
            "Lzydra/shims/Crypto;",
            "sha256Hex",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[DexValue::String("abc".into())],
        )
        .expect("CryptoShim.sha256Hex");
    assert_eq!(
        sha,
        DexValue::String(
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into()
        )
    );

    let crc = runtime
        .vm_mut()
        .invoke_method(
            "Lzydra/shims/Zlib;",
            "crc32",
            "(Ljava/lang/String;)I",
            &[DexValue::String("123456789".into())],
        )
        .expect("ZlibShim.crc32");
    assert_eq!(crc, DexValue::Int(0xcbf4_3926u32 as i32));

    // Exercise WebViewManager, GlesContext, and ZydraMediaController on the live runtime.
    let sid = runtime.webview_session_id();
    runtime.webview().with_session_mut(sid, |s| {
        s.load_url("https://zydra.dev").expect("WebView load_url");
        assert_eq!(s.current_url(), Some("https://zydra.dev"));
    });

    let vs_id = runtime
        .gles_mut()
        .create_shader(gl::VERTEX_SHADER)
        .expect("create GLES vertex shader");
    runtime
        .gles_mut()
        .shader_source(
            vs_id,
            "#version 300 es\nlayout(location = 0) in vec2 p;\nvoid main(){ gl_Position = vec4(p, 0.0, 1.0); }",
        )
        .expect("shader_source");
    runtime
        .gles_mut()
        .compile_shader(vs_id)
        .expect("compile GLSL ES 300 -> WGSL");
    assert!(runtime
        .gles()
        .get_shader_wgsl(vs_id)
        .expect("WGSL output")
        .contains("@vertex"));

    let tiny_png = runtime
        .media()
        .encode_rgba_to_png(2, 2, &[255u8; 16])
        .expect("encode_rgba_to_png");
    assert_eq!(parse_png_dimensions(&tiny_png), (2, 2));
}

fn encode_solid_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut img = image::RgbaImage::new(width, height);
    for px in img.pixels_mut() {
        *px = image::Rgba(rgba);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("encode solid PNG");
    out.into_inner()
}

fn android_attr(
    name: &str,
    res_id: u32,
    value: zydra_apk::TypedValue,
) -> zydra_apk::AxmlAttribute {
    let raw_value = value.as_str().map(str::to_string);
    zydra_apk::AxmlAttribute {
        namespace: Some(zydra_apk::ANDROID_NS_URI.to_string()),
        name: name.to_string(),
        resource_id: Some(res_id),
        raw_value,
        value,
    }
}

fn build_rich_xml_apk_bytes() -> Vec<u8> {
    use zydra_apk::{
        attr_ids, build_test_apk_with_arsc, ArscBuilder, AxmlBuilder, AxmlElement, TestApkSpec,
        TypedValue, COMPLEX_UNIT_DIP,
    };

    let icon_png = encode_solid_png(64, 64, [242, 78, 30, 255]); // distinctive coral icon
    let banner_png = encode_solid_png(160, 80, [16, 188, 108, 255]); // distinctive emerald banner

    let mut arsc = ArscBuilder::new("com.zydra.xmlapp");
    let app_name_id = arsc.add_string("app_name", "Zydra XML Studio");
    let greeting_id = arsc.add_string("greeting", "Xin chào từ Zydra!");
    let hint_id = arsc.add_string("name_hint", "Nhập tên của bạn");
    let terms_id = arsc.add_string("accept_terms", "Đồng ý điều khoản");
    let submit_label_id = arsc.add_string("submit_label", "Gửi ngay");
    let _primary_id = arsc.add_color("colorPrimary", 0xFF15_65C0);
    let _bg_id = arsc.add_color("colorBackground", 0xFFF7_F5F0);

    let icon_id = arsc.add_mipmap("ic_launcher", "res/mipmap-xxhdpi/ic_launcher.png");
    let banner_id = arsc.add_drawable("hero_banner", "res/drawable-xxhdpi/hero_banner.png");
    let btn_bg_id = arsc.add_drawable("btn_bg", "res/drawable/btn_bg.xml");
    let _layout_id = arsc.add_layout("activity_main", "res/layout/activity_main.xml");

    let hero_img_id = arsc.add_id("hero_img");
    let greeting_txt_id = arsc.add_id("greeting_txt");
    let name_input_id = arsc.add_id("name_input");
    let terms_cb_id = arsc.add_id("terms_cb");
    let progress_id = arsc.add_id("load_progress");
    let submit_btn_id = arsc.add_id("submit_btn");

    // Binary AXML `<shape>` drawable for rounded blue button background.
    let mut shape_root = AxmlElement::new("shape");
    let mut solid = AxmlElement::new("solid");
    solid.attributes.push(android_attr(
        "color",
        attr_ids::COLOR,
        TypedValue::ColorRgb8(0xFF15_65C0),
    ));
    let mut corners = AxmlElement::new("corners");
    corners.attributes.push(android_attr(
        "radius",
        attr_ids::RADIUS,
        TypedValue::Dimension(TypedValue::encode_dimension(12.0, COMPLEX_UNIT_DIP)),
    ));
    shape_root.children.push(solid);
    shape_root.children.push(corners);
    let btn_bg_axml = AxmlBuilder::new().encode(&shape_root);

    // Binary AXML `res/layout/activity_main.xml` with ImageView, TextView, EditText, CheckBox,
    // ProgressBar, and Button.
    let mut root = AxmlElement::new("LinearLayout");
    root.attributes.push(android_attr(
        "orientation",
        attr_ids::ORIENTATION,
        TypedValue::IntDec(1), // vertical
    ));
    root.attributes.push(android_attr(
        "padding",
        attr_ids::PADDING,
        TypedValue::Dimension(TypedValue::encode_dimension(16.0, COMPLEX_UNIT_DIP)),
    ));

    let mut hero = AxmlElement::new("ImageView");
    hero.attributes
        .push(android_attr("id", attr_ids::ID, TypedValue::Reference(hero_img_id)));
    hero.attributes
        .push(android_attr("src", attr_ids::SRC, TypedValue::Reference(banner_id)));
    hero.attributes.push(android_attr(
        "layout_height",
        attr_ids::LAYOUT_HEIGHT,
        TypedValue::Dimension(TypedValue::encode_dimension(80.0, COMPLEX_UNIT_DIP)),
    ));
    root.children.push(hero);

    let mut greeting = AxmlElement::new("TextView");
    greeting.attributes.push(android_attr(
        "id",
        attr_ids::ID,
        TypedValue::Reference(greeting_txt_id),
    ));
    greeting.attributes.push(android_attr(
        "text",
        attr_ids::TEXT,
        TypedValue::Reference(greeting_id),
    ));
    root.children.push(greeting);

    let mut edit = AxmlElement::new("EditText");
    edit.attributes.push(android_attr(
        "id",
        attr_ids::ID,
        TypedValue::Reference(name_input_id),
    ));
    edit.attributes.push(android_attr(
        "hint",
        attr_ids::HINT,
        TypedValue::Reference(hint_id),
    ));
    root.children.push(edit);

    let mut checkbox = AxmlElement::new("CheckBox");
    checkbox.attributes.push(android_attr(
        "id",
        attr_ids::ID,
        TypedValue::Reference(terms_cb_id),
    ));
    checkbox.attributes.push(android_attr(
        "text",
        attr_ids::TEXT,
        TypedValue::Reference(terms_id),
    ));
    checkbox.attributes.push(android_attr(
        "checked",
        attr_ids::CHECKED,
        TypedValue::Boolean(false),
    ));
    root.children.push(checkbox);

    let mut progress = AxmlElement::new("ProgressBar");
    progress.attributes.push(android_attr(
        "id",
        attr_ids::ID,
        TypedValue::Reference(progress_id),
    ));
    progress
        .attributes
        .push(android_attr("max", attr_ids::MAX, TypedValue::IntDec(100)));
    progress.attributes.push(android_attr(
        "progress",
        attr_ids::PROGRESS,
        TypedValue::IntDec(70),
    ));
    root.children.push(progress);

    let mut submit = AxmlElement::new("Button");
    submit.attributes.push(android_attr(
        "id",
        attr_ids::ID,
        TypedValue::Reference(submit_btn_id),
    ));
    submit.attributes.push(android_attr(
        "text",
        attr_ids::TEXT,
        TypedValue::Reference(submit_label_id),
    ));
    submit.attributes.push(android_attr(
        "background",
        attr_ids::BACKGROUND,
        TypedValue::Reference(btn_bg_id),
    ));
    root.children.push(submit);

    let layout_axml = AxmlBuilder::new().encode(&root);

    let mut spec = TestApkSpec::minimal(
        "com.zydra.xmlapp",
        "Zydra XML Studio",
        "com.zydra.xmlapp.MainActivity",
    );
    spec.icon_png = Some(icon_png);
    spec.layouts
        .push(("activity_main".to_string(), layout_axml));
    spec.res_files.push((
        "res/drawable-xxhdpi/hero_banner.png".to_string(),
        banner_png,
    ));
    spec.res_files
        .push(("res/drawable/btn_bg.xml".to_string(), btn_bg_axml));

    build_test_apk_with_arsc(&spec, arsc.build(), Some(app_name_id), Some(icon_id))
        .expect("build rich XML test APK")
}

#[tokio::test]
async fn e2e_binary_axml_layout_inflation_real_icon_png_and_interactive_controls() {
    let ws = TempWorkspace::new("xml-inflation");
    let rootfs = ws.path().join("rootfs");
    let apk_path = ws.path().join("xml_studio.apk");
    fs::write(&apk_path, build_rich_xml_apk_bytes()).expect("write rich XML APK");

    let profile = InstanceProfile::new("XML Phone", rootfs);
    let mut cfg = WorkerRuntimeConfig::new(profile, false);
    cfg.use_in_memory_clipboard = true;
    cfg.prefer_gpu = false;
    let mut runtime = WorkerRuntime::new(cfg).expect("create WorkerRuntime");

    // 1. Boot Mini-Launcher and install APK.
    runtime
        .handle_command(WorkerCommand::Launch {
            mode: LaunchMode::MiniLauncher,
        })
        .await
        .expect("Launch MiniLauncher");
    runtime
        .handle_command(WorkerCommand::InstallApk {
            apk_path: apk_path.clone(),
        })
        .await
        .expect("InstallApk");

    // Verify Mini-Launcher renders the real coral icon PNG pixels (not just fallback monogram).
    let launcher_png_events = runtime
        .handle_command(WorkerCommand::CapturePng)
        .await
        .expect("CapturePng launcher");
    let launcher_png_bytes = match &launcher_png_events[0] {
        WorkerEvent::PngCaptured {
            width,
            height,
            png_base64,
        } => {
            assert_eq!((*width, *height), (1080, 2400));
            base64::engine::general_purpose::STANDARD
                .decode(png_base64)
                .expect("decode launcher PNG")
        }
        other => panic!("expected PngCaptured, got {other:?}"),
    };
    let launcher_img = image::load_from_memory(&launcher_png_bytes)
        .expect("parse launcher PNG")
        .to_rgba8();
    let coral_icon_pixels = launcher_img
        .pixels()
        .filter(|p| p[0] > 215 && p[1] < 110 && p[2] < 60)
        .count();
    assert!(
        coral_icon_pixels >= 500,
        "expected real coral APK icon pixels on Mini-Launcher, found only {coral_icon_pixels}"
    );

    // 2. Launch the APK directly and verify binary AXML layout inflation succeeded.
    runtime
        .handle_command(WorkerCommand::Launch {
            mode: LaunchMode::DirectApk {
                package: "com.zydra.xmlapp".to_string(),
                activity: None,
            },
        })
        .await
        .expect("DirectApk launch");
    assert!(
        runtime.active_uses_inflated_layout(),
        "expected real binary AXML layout to be inflated"
    );

    let dump_tree = |rt: &WorkerRuntime| {
        rt.view_tree().dump_ui_tree("com.zydra.xmlapp")
    };
    let root_ui = dump_tree(&runtime);
    assert_eq!(root_ui.class_name, "android.widget.FrameLayout");

    let greeting = find_ui_node(&root_ui, &|n| {
        n.resource_id == "com.zydra.xmlapp:id/greeting_txt"
    })
    .expect("greeting TextView inflated");
    assert_eq!(greeting.text, "Xin chào từ Zydra!");

    let edit = find_ui_node(&root_ui, &|n| {
        n.resource_id == "com.zydra.xmlapp:id/name_input"
    })
    .expect("name EditText inflated");
    let cb = find_ui_node(&root_ui, &|n| {
        n.resource_id == "com.zydra.xmlapp:id/terms_cb"
    })
    .expect("terms CheckBox inflated");
    assert!(!cb.checked);
    let submit = find_ui_node(&root_ui, &|n| {
        n.resource_id == "com.zydra.xmlapp:id/submit_btn"
    })
    .expect("submit Button inflated");
    assert_eq!(submit.text, "Gửi ngay");

    // 3. Focus EditText and type Unicode text.
    let edit_x = ((edit.bounds.left + edit.bounds.right) / 2) as f32;
    let edit_y = ((edit.bounds.top + edit.bounds.bottom) / 2) as f32;
    runtime
        .handle_command(WorkerCommand::SendInput {
            event: InputEvent::Tap {
                x: edit_x,
                y: edit_y,
            },
        })
        .await
        .expect("Tap EditText");
    runtime
        .handle_command(WorkerCommand::SendInput {
            event: InputEvent::Text {
                text: "Linh".to_string(),
            },
        })
        .await
        .expect("Type into EditText");

    // 4. Tap CheckBox (TouchDown -> Tap) and verify checked toggled AND EditText preserved.
    let cb_x = ((cb.bounds.left + cb.bounds.right) / 2) as f32;
    let cb_y = ((cb.bounds.top + cb.bounds.bottom) / 2) as f32;
    runtime
        .handle_command(WorkerCommand::SendInput {
            event: InputEvent::TouchDown {
                pointer_id: 0,
                x: cb_x,
                y: cb_y,
            },
        })
        .await
        .expect("TouchDown CheckBox");
    runtime
        .handle_command(WorkerCommand::SendInput {
            event: InputEvent::Tap { x: cb_x, y: cb_y },
        })
        .await
        .expect("Tap CheckBox");

    // 5. Tap submit Button (TouchDown -> Tap) and verify state preserved & button not stuck pressed.
    let btn_x = ((submit.bounds.left + submit.bounds.right) / 2) as f32;
    let btn_y = ((submit.bounds.top + submit.bounds.bottom) / 2) as f32;
    runtime
        .handle_command(WorkerCommand::SendInput {
            event: InputEvent::TouchDown {
                pointer_id: 0,
                x: btn_x,
                y: btn_y,
            },
        })
        .await
        .expect("TouchDown Button");
    runtime
        .handle_command(WorkerCommand::SendInput {
            event: InputEvent::Tap { x: btn_x, y: btn_y },
        })
        .await
        .expect("Tap Button");

    let after_ui = dump_tree(&runtime);
    let after_edit = find_ui_node(&after_ui, &|n| {
        n.resource_id == "com.zydra.xmlapp:id/name_input"
    })
    .expect("EditText still present");
    assert_eq!(after_edit.text, "Linh", "EditText state must survive clicks");
    let after_cb = find_ui_node(&after_ui, &|n| {
        n.resource_id == "com.zydra.xmlapp:id/terms_cb"
    })
    .expect("CheckBox still present");
    assert!(after_cb.checked, "CheckBox must toggle and stay checked");
    assert_eq!(runtime.tap_count(), 2);

    // Verify submit button is NOT stuck pressed after TouchDown -> Tap.
    if let Some(btn_node) = runtime.view_tree().find_by_id("submit_btn") {
        if let zydra_fw_ui::WidgetKind::Button { pressed, .. } = btn_node.kind {
            assert!(!pressed, "Button must clear pressed state after Tap");
        }
    }

    // 6. Capture full-resolution PNG and verify real drawable banner + coral icon + blue theme pixels.
    let app_png_events = runtime
        .handle_command(WorkerCommand::CapturePng)
        .await
        .expect("CapturePng activity");
    let app_png_bytes = match &app_png_events[0] {
        WorkerEvent::PngCaptured {
            width,
            height,
            png_base64,
        } => {
            assert_eq!((*width, *height), (1080, 2400));
            base64::engine::general_purpose::STANDARD
                .decode(png_base64)
                .expect("decode activity PNG")
        }
        other => panic!("expected PngCaptured, got {other:?}"),
    };
    let app_img = image::load_from_memory(&app_png_bytes)
        .expect("parse activity PNG")
        .to_rgba8();
    let emerald_banner_pixels = app_img
        .pixels()
        .filter(|p| p[1] > 165 && p[0] < 50 && p[2] > 80 && p[2] < 140)
        .count();
    let coral_header_icon_pixels = app_img
        .pixels()
        .filter(|p| p[0] > 215 && p[1] < 110 && p[2] < 60)
        .count();
    let blue_theme_pixels = app_img
        .pixels()
        .filter(|p| p[2] > 160 && p[0] < 60)
        .count();
    assert!(
        emerald_banner_pixels >= 1000,
        "expected decoded @drawable/hero_banner emerald pixels, got {emerald_banner_pixels}"
    );
    assert!(
        coral_header_icon_pixels >= 400,
        "expected decoded @mipmap/ic_launcher coral pixels in header, got {coral_header_icon_pixels}"
    );
    assert!(
        blue_theme_pixels >= 5000,
        "expected colorPrimary/shape blue pixels in rendered frame, got {blue_theme_pixels}"
    );
}

#[tokio::test]
async fn e2e_flutter_and_webview_apks_render_branded_ui_without_crashing_on_unshimmed_so_or_bad_html()
{
    use zydra_apk::{attr_ids, build_test_apk, AxmlBuilder, AxmlElement, TestApkSpec, TypedValue};

    let ws = TempWorkspace::new("flutter-webview");
    let rootfs = ws.path().join("rootfs");
    let profile = InstanceProfile::new("Hybrid Phone", rootfs);
    let mut cfg = WorkerRuntimeConfig::new(profile, false);
    cfg.use_in_memory_clipboard = true;
    cfg.prefer_gpu = false;
    let mut runtime = WorkerRuntime::new(cfg).expect("create WorkerRuntime");

    // 1. Flutter APK with unshimmed ARM64 libflutter.so + decoy admob layout XML + real icon.
    let mut decoy_xml = AxmlElement::new("LinearLayout");
    let mut decoy_txt = AxmlElement::new("TextView");
    decoy_txt.attributes.push(android_attr(
        "text",
        attr_ids::TEXT,
        TypedValue::String("AdMob Decoy Banner".to_string()),
    ));
    decoy_xml.children.push(decoy_txt);

    let mut flutter_spec = TestApkSpec::minimal(
        "com.example.flutterapp",
        "SAMCO Fleet",
        "com.example.flutterapp.MainActivity",
    );
    flutter_spec.icon_png = Some(encode_solid_png(64, 64, [235, 160, 20, 255]));
    flutter_spec
        .extra_strings
        .push(("route_title".to_string(), "Lộ trình thu gom hôm nay".to_string()));
    flutter_spec.assets.push((
        "flutter_assets/kernel_blob.bin".to_string(),
        b"flutter-snapshot".to_vec(),
    ));
    flutter_spec.native_libs.push((
        "arm64-v8a".to_string(),
        "libflutter.so".to_string(),
        b"NOT_A_VALID_ELF_BUT_SHOULD_NOT_ABORT_LAUNCH".to_vec(),
    ));
    flutter_spec
        .layouts
        .push(("admob_banner".to_string(), AxmlBuilder::new().encode(&decoy_xml)));

    let flutter_apk = ws.path().join("flutter.apk");
    fs::write(&flutter_apk, build_test_apk(&flutter_spec).expect("build flutter apk")).unwrap();

    runtime
        .handle_command(WorkerCommand::InstallApk {
            apk_path: flutter_apk,
        })
        .await
        .expect("install flutter APK");
    runtime
        .handle_command(WorkerCommand::Launch {
            mode: LaunchMode::DirectApk {
                package: "com.example.flutterapp".to_string(),
                activity: None,
            },
        })
        .await
        .expect("launch Flutter APK must succeed even with unshimmed libflutter.so");
    assert!(
        !runtime.active_uses_inflated_layout(),
        "Flutter app must NOT accidentally inflate decoy admob_banner.xml"
    );

    let flutter_xml = runtime
        .view_tree()
        .dump_ui_tree("com.example.flutterapp")
        .to_uiautomator_xml();
    assert!(flutter_xml.contains("Flutter"));
    assert!(flutter_xml.contains("Lộ trình thu gom hôm nay"));
    assert!(!flutter_xml.contains("AdMob Decoy Banner"));

    // 2. Hybrid WebView APK with malformed reversed `</title>...<title>` HTML.
    let mut web_spec = TestApkSpec::minimal(
        "com.example.webapp",
        "Zydra Web Hybrid",
        "com.example.webapp.MainActivity",
    );
    web_spec.icon_png = Some(encode_solid_png(48, 48, [45, 130, 230, 255]));
    web_spec.assets.push((
        "www/index.html".to_string(),
        b"</title><html><head><title>Portal</title></head><body><h1>Hello WebView</h1></body></html>"
            .to_vec(),
    ));
    let web_apk = ws.path().join("webapp.apk");
    fs::write(&web_apk, build_test_apk(&web_spec).expect("build web apk")).unwrap();

    runtime
        .handle_command(WorkerCommand::InstallApk { apk_path: web_apk })
        .await
        .expect("install webview APK");
    runtime
        .handle_command(WorkerCommand::Launch {
            mode: LaunchMode::DirectApk {
                package: "com.example.webapp".to_string(),
                activity: None,
            },
        })
        .await
        .expect("launch WebView APK must not panic on malformed HTML");

    let web_xml = runtime
        .view_tree()
        .dump_ui_tree("com.example.webapp")
        .to_uiautomator_xml();
    assert!(web_xml.contains("WebView"));
    assert!(web_xml.contains("Hello WebView"));
}
