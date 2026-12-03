//! Execution handlers for all `zydra` CLI commands.

use crate::cli::{
    parse_vec3, Cli, Command, DaemonAction, DaemonStartArgs, DebugAction, DeviceAction,
    InputAction, InstanceAction, LeaseAction, PackageAction, ScreenAction, SnapshotAction,
    UiAction,
};
use crate::presets::identity_from_preset;
use base64::Engine as _;
use serde_json::json;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zydra_abi::InstanceController;
use zydra_client::ZydraClient;
use zydra_mcp::McpServer;
use zydra_proto::{
    default_home_dir, default_socket_path, CloneInstanceParams, CreateInstanceParams,
    InstallPackageParams, LeaseAcquireParams, StartInstanceParams,
};
use zydra_types::{
    GpsPoint, HookSpec, InputEvent, InstanceProfile, InstanceStatus, LaunchMode, ResourceLimits,
    UiNode, ZydraError, ZydraResult,
};

macro_rules! emit_json {
    ($val:expr) => {{
        let text = serde_json::to_string_pretty($val)
            .map_err(|e| ZydraError::Internal(format!("serialize JSON output: {}", e)))?;
        println!("{}", text);
        Ok::<(), ZydraError>(())
    }};
}

pub async fn run(cli: Cli) -> ZydraResult<()> {
    let socket_path = cli.socket.clone().unwrap_or_else(default_socket_path);
    let as_json = cli.json;

    match cli.command {
        Command::Daemon {
            action: DaemonAction::Start(args),
        } => handle_daemon_start(args, cli.socket, as_json).await,

        Command::Daemon {
            action: DaemonAction::Stop,
        } => {
            let client = connect_cli(&socket_path).await?;
            client.shutdown_daemon().await?;
            if as_json {
                print_json(&json!({ "stopped": true, "socket": socket_path }))?;
            } else {
                println!("zydrad shutdown requested ({})", socket_path.display());
            }
            Ok(())
        }

        Command::Mcp => {
            let client = ZydraClient::connect_with_name(&socket_path, "zydra-mcp-stdio").await?;
            let controller: Arc<dyn InstanceController> = Arc::new(client);
            let server = McpServer::new(controller);
            server.serve_stdio().await
        }

        Command::Status => {
            let client = connect_cli(&socket_path).await?;
            let status = client.daemon_status().await?;
            if as_json {
                emit_json!(&status)?;
            } else {
                println!("zydrad v{} (pid {})", status.version, status.pid);
                println!("  uptime:     {}s", status.uptime_secs);
                println!("  socket:     {}", status.socket_path.display());
                println!("  api:        http://{}", status.api_bind);
                match status.adb_server_port {
                    Some(port) => println!("  adb host:   127.0.0.1:{}", port),
                    None => println!("  adb host:   disabled"),
                }
                println!(
                    "  instances:  {} total ({} running)",
                    status.total_instances, status.ram_budget.running_instances
                );
                println!("  leases:     {} active", status.active_leases);
                println!(
                    "  ram budget: {} / {} MB used ({} MB available, host {} MB, max ~{} instances)",
                    status.ram_budget.used_mb,
                    status.ram_budget.budget_mb,
                    status.ram_budget.available_mb,
                    status.ram_budget.host_total_mb,
                    status.ram_budget.max_recommended_instances
                );
            }
            Ok(())
        }

        Command::RamBudget => {
            let client = connect_cli(&socket_path).await?;
            let budget = client.ram_budget().await?;
            if as_json {
                emit_json!(&budget)?;
            } else {
                println!("Host RAM:            {} MB", budget.host_total_mb);
                println!("Fleet Budget:        {} MB", budget.budget_mb);
                println!("Allocated (Running): {} MB", budget.used_mb);
                println!("Available:           {} MB", budget.available_mb);
                println!("Running Instances:   {}", budget.running_instances);
                println!("Max Recommended:     {}", budget.max_recommended_instances);
            }
            Ok(())
        }

        Command::Instance { action } => {
            let client = connect_cli(&socket_path).await?;
            handle_instance(&client, action, as_json).await
        }

        Command::Package { action } => {
            let client = connect_cli(&socket_path).await?;
            handle_package(&client, action, as_json).await
        }

        Command::Input { action } => {
            let client = connect_cli(&socket_path).await?;
            handle_input(&client, action, as_json).await
        }

        Command::Screen { action } => {
            let client = connect_cli(&socket_path).await?;
            handle_screen(&client, action, as_json).await
        }

        Command::Ui { action } => {
            let client = connect_cli(&socket_path).await?;
            handle_ui(&client, action, as_json).await
        }

        Command::Snapshot { action } => {
            let client = connect_cli(&socket_path).await?;
            handle_snapshot(&client, action, as_json).await
        }

        Command::Lease { action } => {
            let client = connect_cli(&socket_path).await?;
            handle_lease(&client, action, as_json).await
        }

        Command::Device { action } => {
            let client = connect_cli(&socket_path).await?;
            handle_device(&client, action, as_json).await
        }

        Command::Debug { action } => {
            let client = connect_cli(&socket_path).await?;
            handle_debug(&client, action, as_json).await
        }
    }
}

async fn connect_cli(socket_path: &Path) -> ZydraResult<ZydraClient> {
    ZydraClient::connect_with_name(socket_path, "zydra-cli").await
}

fn print_json(value: &serde_json::Value) -> ZydraResult<()> {
    emit_json!(value)
}

fn status_label(status: InstanceStatus) -> &'static str {
    match status {
        InstanceStatus::Stopped => "stopped",
        InstanceStatus::Starting => "starting",
        InstanceStatus::Running => "running",
        InstanceStatus::Headless => "headless",
        InstanceStatus::Paused => "paused",
        InstanceStatus::Error => "error",
    }
}

fn discover_daemon_binary(explicit: Option<PathBuf>) -> PathBuf {
    if let Some(path) = explicit {
        return path;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("zydrad");
            if sibling.is_file() {
                return sibling;
            }
            let helpers = dir.join("../Helpers/zydrad");
            if helpers.is_file() {
                return helpers;
            }
        }
    }
    PathBuf::from("zydrad")
}

async fn handle_daemon_start(
    args: DaemonStartArgs,
    socket_override: Option<PathBuf>,
    as_json: bool,
) -> ZydraResult<()> {
    let home_dir = args.home.clone().unwrap_or_else(default_home_dir);
    let socket_path = socket_override.unwrap_or_else(|| home_dir.join("daemon.sock"));

    // If `zydrad` is already reachable on this socket, return its status cleanly.
    if let Ok(client) = connect_cli(&socket_path).await {
        let status = client.daemon_status().await?;
        if as_json {
            print_json(&json!({ "already_running": true, "status": status }))?;
        } else {
            println!(
                "zydrad is already running (pid {}, socket {})",
                status.pid,
                status.socket_path.display()
            );
        }
        return Ok(());
    }

    std::fs::create_dir_all(&home_dir)?;
    let log_path = home_dir.join("zydrad.log");
    let log_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;
    let log_err = log_file.try_clone()?;

    let daemon_bin = discover_daemon_binary(args.daemon_bin);
    let mut cmd = StdCommand::new(&daemon_bin);
    cmd.arg("--home")
        .arg(&home_dir)
        .arg("--socket")
        .arg(&socket_path)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err));

    if let Some(api_bind) = args.api_bind {
        cmd.arg("--api-bind").arg(api_bind);
    }
    if let Some(api_token) = args.api_token {
        cmd.arg("--api-token").arg(api_token);
    }
    if let Some(adb_port) = args.adb_port {
        cmd.arg("--adb-port").arg(adb_port.to_string());
    }
    if args.no_adb {
        cmd.arg("--no-adb");
    }
    if let Some(worker_bin) = args.worker_bin {
        cmd.arg("--worker-bin").arg(worker_bin);
    }
    if args.in_process {
        cmd.arg("--in-process");
    }
    if args.sandbox {
        cmd.arg("--sandbox");
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Start in its own process group so `zydrad` stays detached after the CLI exits.
        cmd.process_group(0);
    }

    let _child = cmd.spawn().map_err(|err| {
        ZydraError::Runtime(format!(
            "failed to spawn '{}' (ensure zydrad is built or pass --daemon-bin): {}",
            daemon_bin.display(),
            err
        ))
    })?;

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(client) = connect_cli(&socket_path).await {
            let status = client.daemon_status().await?;
            if as_json {
                emit_json!(&status)?;
            } else {
                println!(
                    "zydrad started (pid {}, socket {}, api http://{}, log {})",
                    status.pid,
                    status.socket_path.display(),
                    status.api_bind,
                    log_path.display()
                );
            }
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(ZydraError::BootTimeout(5000));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn handle_instance(
    client: &ZydraClient,
    action: InstanceAction,
    as_json: bool,
) -> ZydraResult<()> {
    match action {
        InstanceAction::Create {
            name,
            preset,
            max_ram_mb,
            gc_heap_mb,
        } => {
            let identity = match preset {
                Some(p) => Some(identity_from_preset(&p)?),
                None => None,
            };
            let limits = if max_ram_mb.is_some() || gc_heap_mb.is_some() {
                let mut l = ResourceLimits::default();
                if let Some(m) = max_ram_mb {
                    l.max_ram_mb = m;
                }
                if let Some(g) = gc_heap_mb {
                    l.gc_heap_mb = g;
                }
                Some(l)
            } else {
                None
            };
            let profile = client
                .create_instance(CreateInstanceParams {
                    name,
                    identity,
                    network: None,
                    limits,
                })
                .await?;
            if as_json {
                emit_json!(&profile)?;
            } else {
                println!(
                    "Created instance '{}' (id: {}, model: {}, ram_limit: {} MB)",
                    profile.name, profile.id, profile.identity.model, profile.limits.max_ram_mb
                );
            }
        }

        InstanceAction::List => {
            let list = client.list_instances().await?;
            if as_json {
                emit_json!(&list)?;
            } else if list.is_empty() {
                println!("No instances found. Create one with `zydra instance create <name>`.");
            } else {
                println!(
                    "{:<18} {:<20} {:<10} {:<16} {:<8} {:<8}",
                    "ID", "NAME", "STATUS", "MODEL", "ADB", "JDWP"
                );
                for p in list {
                    let adb = p
                        .adb_port
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "-".to_string());
                    let jdwp = p
                        .jdwp_port
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "-".to_string());
                    println!(
                        "{:<18} {:<20} {:<10} {:<16} {:<8} {:<8}",
                        p.id.as_str(),
                        truncate(&p.name, 20),
                        status_label(p.status),
                        truncate(&p.identity.model, 16),
                        adb,
                        jdwp
                    );
                }
            }
        }

        InstanceAction::Get { id } => {
            let profile = client.get_instance(&id).await?;
            if as_json {
                emit_json!(&profile)?;
            } else {
                print_instance_detail(&profile);
            }
        }

        InstanceAction::Start {
            id,
            package,
            activity,
            headless,
            force,
        } => {
            let launch_mode = if headless {
                LaunchMode::Headless { package }
            } else if let Some(pkg) = package {
                LaunchMode::DirectApk {
                    package: pkg,
                    activity,
                }
            } else {
                LaunchMode::MiniLauncher
            };
            let profile = client
                .start_instance(StartInstanceParams {
                    instance: id,
                    launch_mode,
                    force,
                })
                .await?;
            if as_json {
                emit_json!(&profile)?;
            } else {
                println!(
                    "Started '{}' ({}) status={} adb={:?} jdwp={:?}",
                    profile.name,
                    profile.id,
                    status_label(profile.status),
                    profile.adb_port,
                    profile.jdwp_port
                );
            }
        }

        InstanceAction::Stop { id } => {
            client.stop_instance(&id).await?;
            if as_json {
                print_json(&json!({ "stopped": true, "instance": id }))?;
            } else {
                println!("Stopped instance '{}'", id);
            }
        }

        InstanceAction::Clone { src, new_name } => {
            let cloned = client
                .clone_instance(CloneInstanceParams {
                    source: src,
                    new_name,
                })
                .await?;
            if as_json {
                emit_json!(&cloned)?;
            } else {
                println!(
                    "Cloned '{}' (id: {}, serial: {}, packages: {})",
                    cloned.name,
                    cloned.id,
                    cloned.identity.serial,
                    cloned.installed_packages.len()
                );
            }
        }

        InstanceAction::Delete { id } => {
            client.delete_instance(&id).await?;
            if as_json {
                print_json(&json!({ "deleted": true, "instance": id }))?;
            } else {
                println!("Deleted instance '{}'", id);
            }
        }

        InstanceAction::Metrics { id } => {
            let m = client.instance_metrics(&id).await?;
            if as_json {
                emit_json!(&m)?;
            } else {
                println!("Instance metrics for '{}':", id);
                println!("  pid:      {:?}", m.pid);
                println!("  rss:      {:.1} MB", m.rss_mb);
                println!("  gc heap:  {:.1} MB", m.gc_heap_mb);
                println!("  cpu:      {:.1}%", m.cpu_pct);
                println!("  boot:     {} ms", m.boot_ms);
                println!("  fps:      {:.1} ({} frames)", m.fps, m.frame_count);
                println!("  threads:  {}", m.active_threads);
            }
        }
    }
    Ok(())
}

async fn handle_package(
    client: &ZydraClient,
    action: PackageAction,
    as_json: bool,
) -> ZydraResult<()> {
    match action {
        PackageAction::Install {
            instance,
            apk_path,
            grant_permissions,
        } => {
            let resolved_path = std::fs::canonicalize(&apk_path).unwrap_or(apk_path);
            let pkg = client
                .install_package(InstallPackageParams {
                    instance,
                    apk_path: resolved_path,
                    grant_permissions,
                })
                .await?;
            if as_json {
                emit_json!(&pkg)?;
            } else {
                println!(
                    "Installed {} ({} v{} [{}], arm64_native={}, {} bytes)",
                    pkg.package_name,
                    pkg.label,
                    pkg.version_name,
                    pkg.version_code,
                    pkg.has_native_arm64,
                    pkg.size_bytes
                );
            }
        }

        PackageAction::Uninstall { instance, pkg } => {
            client.uninstall_package(&instance, &pkg).await?;
            if as_json {
                print_json(&json!({ "uninstalled": true, "instance": instance, "package": pkg }))?;
            } else {
                println!("Uninstalled {} from '{}'", pkg, instance);
            }
        }

        PackageAction::List { instance } => {
            let pkgs = client.list_packages(&instance).await?;
            if as_json {
                emit_json!(&pkgs)?;
            } else if pkgs.is_empty() {
                println!("No packages installed on '{}'", instance);
            } else {
                println!("{:<36} {:<20} {:<12} {:<8}", "PACKAGE", "LABEL", "VERSION", "ARM64");
                for p in pkgs {
                    println!(
                        "{:<36} {:<20} {:<12} {:<8}",
                        truncate(&p.package_name, 36),
                        truncate(&p.label, 20),
                        truncate(&p.version_name, 12),
                        if p.has_native_arm64 { "yes" } else { "dex" }
                    );
                }
            }
        }

        PackageAction::Launch {
            instance,
            pkg,
            activity,
        } => {
            client.launch_package(&instance, &pkg, activity).await?;
            if as_json {
                print_json(&json!({ "launched": true, "instance": instance, "package": pkg }))?;
            } else {
                println!("Launched {} on '{}'", pkg, instance);
            }
        }
    }
    Ok(())
}

async fn handle_input(
    client: &ZydraClient,
    action: InputAction,
    as_json: bool,
) -> ZydraResult<()> {
    match action {
        InputAction::Tap { instance, x, y } => {
            client.send_input(&instance, InputEvent::Tap { x, y }).await?;
            emit_ok(as_json, &format!("Tapped ({}, {}) on '{}'", x, y, instance))?;
        }
        InputAction::Swipe {
            instance,
            x1,
            y1,
            x2,
            y2,
            duration_ms,
        } => {
            client
                .send_input(
                    &instance,
                    InputEvent::Swipe {
                        x1,
                        y1,
                        x2,
                        y2,
                        duration_ms,
                    },
                )
                .await?;
            emit_ok(
                as_json,
                &format!(
                    "Swiped ({}, {}) -> ({}, {}) in {}ms on '{}'",
                    x1, y1, x2, y2, duration_ms, instance
                ),
            )?;
        }
        InputAction::Text { instance, text } => {
            client
                .send_input(&instance, InputEvent::Text { text })
                .await?;
            emit_ok(as_json, &format!("Sent text to '{}'", instance))?;
        }
        InputAction::Key {
            instance,
            keycode,
            down,
            up,
        } => {
            if down {
                client
                    .send_input(&instance, InputEvent::Key { keycode, down: true })
                    .await?;
            } else if up {
                client
                    .send_input(
                        &instance,
                        InputEvent::Key {
                            keycode,
                            down: false,
                        },
                    )
                    .await?;
            } else {
                client
                    .send_input(&instance, InputEvent::Key { keycode, down: true })
                    .await?;
                client
                    .send_input(
                        &instance,
                        InputEvent::Key {
                            keycode,
                            down: false,
                        },
                    )
                    .await?;
            }
            emit_ok(
                as_json,
                &format!("Sent keycode {} to '{}'", keycode, instance),
            )?;
        }
        InputAction::Back { instance } => {
            client.send_input(&instance, InputEvent::Back).await?;
            emit_ok(as_json, &format!("Sent Back to '{}'", instance))?;
        }
        InputAction::Home { instance } => {
            client.send_input(&instance, InputEvent::Home).await?;
            emit_ok(as_json, &format!("Sent Home to '{}'", instance))?;
        }
        InputAction::Recents { instance } => {
            client.send_input(&instance, InputEvent::Recents).await?;
            emit_ok(as_json, &format!("Sent Recents to '{}'", instance))?;
        }
        InputAction::Rotate { instance, degrees } => {
            validate_orientation(degrees)?;
            client
                .send_input(&instance, InputEvent::Rotate { degrees })
                .await?;
            emit_ok(
                as_json,
                &format!("Rotated '{}' to {} degrees", instance, degrees),
            )?;
        }
    }
    Ok(())
}

async fn handle_screen(
    client: &ZydraClient,
    action: ScreenAction,
    as_json: bool,
) -> ZydraResult<()> {
    match action {
        ScreenAction::Capture { instance, output } => {
            let cap = client.capture_screen(&instance).await?;
            let png_bytes = base64::engine::general_purpose::STANDARD
                .decode(&cap.png_base64)
                .map_err(|e| ZydraError::Protocol(format!("invalid base64 screenshot: {}", e)))?;

            if let Some(out_path) = output {
                if out_path.as_os_str() == "-" {
                    let mut stdout = std::io::stdout().lock();
                    stdout.write_all(&png_bytes)?;
                    stdout.flush()?;
                } else {
                    if let Some(parent) = out_path.parent() {
                        if !parent.as_os_str().is_empty() {
                            std::fs::create_dir_all(parent)?;
                        }
                    }
                    std::fs::write(&out_path, &png_bytes)?;
                    if as_json {
                        print_json(&json!({
                            "path": out_path,
                            "width": cap.width,
                            "height": cap.height,
                            "bytes": png_bytes.len(),
                        }))?;
                    } else {
                        println!(
                            "Saved {}x{} PNG ({} bytes) to {}",
                            cap.width,
                            cap.height,
                            png_bytes.len(),
                            out_path.display()
                        );
                    }
                }
            } else if as_json {
                emit_json!(&cap)?;
            } else {
                println!(
                    "Captured {}x{} PNG ({} bytes). Pass `-o out.png` to save to disk or `--json` for base64.",
                    cap.width,
                    cap.height,
                    png_bytes.len()
                );
            }
        }
        ScreenAction::Surface { instance } => {
            let desc = client.surface_info(&instance).await?;
            if as_json {
                emit_json!(&desc)?;
            } else {
                println!("Surface for '{}':", instance);
                println!("  dimensions: {}x{} (stride {})", desc.width, desc.height, desc.stride_bytes);
                println!("  generation: {}", desc.generation);
                println!("  headless:   {}", desc.headless);
                println!("  iosurface:  {:?}", desc.io_surface_id);
                println!("  shm_path:   {:?}", desc.shm_path);
            }
        }
    }
    Ok(())
}

async fn handle_ui(client: &ZydraClient, action: UiAction, as_json: bool) -> ZydraResult<()> {
    match action {
        UiAction::Dump { instance, xml } => {
            let tree = client.dump_ui_tree(&instance).await?;
            if xml {
                let xml_str = tree.to_uiautomator_xml();
                if as_json {
                    print_json(&json!({ "xml": xml_str }))?;
                } else {
                    print!("{}", xml_str);
                }
            } else if as_json {
                emit_json!(&tree)?;
            } else {
                print_ui_tree(&tree, 0);
            }
        }
    }
    Ok(())
}

async fn handle_snapshot(
    client: &ZydraClient,
    action: SnapshotAction,
    as_json: bool,
) -> ZydraResult<()> {
    match action {
        SnapshotAction::Create { instance, name } => {
            let snap = client.create_snapshot(&instance, &name).await?;
            if as_json {
                emit_json!(&snap)?;
            } else {
                println!(
                    "Created snapshot '{}' (id: {}, cow={}, {} bytes)",
                    snap.name, snap.id, snap.apfs_cow, snap.size_bytes
                );
            }
        }
        SnapshotAction::Restore {
            instance,
            snapshot_id,
        } => {
            client.restore_snapshot(&instance, &snapshot_id).await?;
            emit_ok(
                as_json,
                &format!("Restored snapshot '{}' on '{}'", snapshot_id, instance),
            )?;
        }
        SnapshotAction::List { instance } => {
            let snaps = client.list_snapshots(&instance).await?;
            if as_json {
                emit_json!(&snaps)?;
            } else if snaps.is_empty() {
                println!("No snapshots for '{}'", instance);
            } else {
                println!("{:<18} {:<24} {:<8} {:<12}", "ID", "NAME", "COW", "SIZE");
                for s in snaps {
                    println!(
                        "{:<18} {:<24} {:<8} {:<12}",
                        s.id,
                        truncate(&s.name, 24),
                        if s.apfs_cow { "apfs" } else { "copy" },
                        s.size_bytes
                    );
                }
            }
        }
        SnapshotAction::Delete {
            instance,
            snapshot_id,
        } => {
            client.delete_snapshot(&instance, &snapshot_id).await?;
            emit_ok(
                as_json,
                &format!("Deleted snapshot '{}' from '{}'", snapshot_id, instance),
            )?;
        }
    }
    Ok(())
}

async fn handle_lease(
    client: &ZydraClient,
    action: LeaseAction,
    as_json: bool,
) -> ZydraResult<()> {
    match action {
        LeaseAction::Acquire {
            holder,
            source,
            ttl,
            visible,
        } => {
            let lease = client
                .acquire_lease(LeaseAcquireParams {
                    holder,
                    source_instance: source,
                    ttl_seconds: ttl,
                    headless: !visible,
                })
                .await?;
            if as_json {
                emit_json!(&lease)?;
            } else {
                println!(
                    "Acquired lease '{}' -> instance '{}' (holder: {}, expires: {})",
                    lease.lease_id, lease.instance_id, lease.holder, lease.expires_at
                );
            }
        }
        LeaseAction::Release { lease_id } => {
            client.release_lease(&lease_id).await?;
            emit_ok(as_json, &format!("Released lease '{}'", lease_id))?;
        }
        LeaseAction::List => {
            let leases = client.list_leases().await?;
            if as_json {
                emit_json!(&leases)?;
            } else if leases.is_empty() {
                println!("No active leases.");
            } else {
                println!(
                    "{:<16} {:<18} {:<20} {:<26}",
                    "LEASE ID", "INSTANCE", "HOLDER", "EXPIRES AT"
                );
                for l in leases {
                    println!(
                        "{:<16} {:<18} {:<20} {:<26}",
                        l.lease_id,
                        l.instance_id.as_str(),
                        truncate(&l.holder, 20),
                        l.expires_at.to_rfc3339()
                    );
                }
            }
        }
    }
    Ok(())
}

async fn handle_device(
    client: &ZydraClient,
    action: DeviceAction,
    as_json: bool,
) -> ZydraResult<()> {
    match action {
        DeviceAction::Gps {
            instance,
            latitude,
            longitude,
            altitude,
            speed,
            bearing,
            accuracy,
        } => {
            let gps = GpsPoint {
                latitude,
                longitude,
                altitude_m: altitude,
                speed_mps: speed,
                bearing_deg: bearing,
                accuracy_m: accuracy,
            };
            client.set_gps(&instance, gps).await?;
            if as_json {
                print_json(&json!({ "ok": true, "instance": instance, "gps": gps }))?;
            } else {
                println!(
                    "Updated GPS for '{}' -> ({:.6}, {:.6}) alt={:.1}m",
                    instance, gps.latitude, gps.longitude, gps.altitude_m
                );
            }
        }

        DeviceAction::Sensors {
            instance,
            battery,
            charging,
            temp,
            accel,
            gyro,
            orientation,
        } => {
            let mut sensors = client.get_instance(&instance).await?.sensors;
            if let Some(level) = battery {
                if level > 100 {
                    return Err(ZydraError::Usage(format!(
                        "battery level {} must be between 0 and 100",
                        level
                    )));
                }
                sensors.battery_level = level;
            }
            if let Some(c) = charging {
                sensors.battery_charging = c;
            }
            if let Some(t) = temp {
                sensors.battery_temp_c = t;
            }
            if let Some(a) = accel {
                sensors.accelerometer = parse_vec3(&a)?;
            }
            if let Some(g) = gyro {
                sensors.gyroscope = parse_vec3(&g)?;
            }
            if let Some(deg) = orientation {
                validate_orientation(deg)?;
                sensors.orientation_deg = deg;
            }
            client.set_sensors(&instance, sensors).await?;
            if as_json {
                print_json(&json!({ "ok": true, "instance": instance, "sensors": sensors }))?;
            } else {
                println!(
                    "Updated sensors for '{}' (battery={}%, charging={}, orientation={}°)",
                    instance,
                    sensors.battery_level,
                    sensors.battery_charging,
                    sensors.orientation_deg
                );
            }
        }

        DeviceAction::Network {
            instance,
            proxy_kind,
            proxy_host,
            proxy_port,
            proxy_user,
            proxy_pass,
            mitm,
            ssl_pinning_bypass,
            offline,
            latency_ms,
            bandwidth_kbps,
        } => {
            let mut net = client.get_instance(&instance).await?.network;
            if let Some(k) = proxy_kind {
                net.proxy_kind = k.into();
            }
            if let Some(h) = proxy_host {
                net.proxy_host = if h.is_empty() { None } else { Some(h) };
            }
            if let Some(p) = proxy_port {
                net.proxy_port = Some(p);
            }
            if let Some(u) = proxy_user {
                net.proxy_username = if u.is_empty() { None } else { Some(u) };
            }
            if let Some(pw) = proxy_pass {
                net.proxy_password = if pw.is_empty() { None } else { Some(pw) };
            }
            if let Some(m) = mitm {
                net.mitm_enabled = m;
            }
            if let Some(s) = ssl_pinning_bypass {
                net.ssl_pinning_bypass = s;
            }
            if let Some(off) = offline {
                net.offline = off;
            }
            if let Some(lat) = latency_ms {
                net.latency_ms = lat;
            }
            if let Some(bw) = bandwidth_kbps {
                net.bandwidth_kbps = if bw == 0 { None } else { Some(bw) };
            }
            client.set_network(&instance, net.clone()).await?;
            if as_json {
                print_json(&json!({ "ok": true, "instance": instance, "network": net }))?;
            } else {
                println!(
                    "Updated network for '{}' (proxy={:?}, mitm={}, ssl_bypass={}, offline={})",
                    instance, net.proxy_kind, net.mitm_enabled, net.ssl_pinning_bypass, net.offline
                );
            }
        }

        DeviceAction::Identity {
            instance,
            preset,
            model,
            manufacturer,
            brand,
            device,
            serial,
            android_id,
            locale,
            timezone,
            width,
            height,
            dpi,
        } => {
            let mut identity = match preset {
                Some(p) => identity_from_preset(&p)?,
                None => client.get_instance(&instance).await?.identity,
            };
            if let Some(v) = model {
                identity.model = v;
            }
            if let Some(v) = manufacturer {
                identity.manufacturer = v;
            }
            if let Some(v) = brand {
                identity.brand = v;
            }
            if let Some(v) = device {
                identity.device = v;
            }
            if let Some(v) = serial {
                identity.serial = v;
            }
            if let Some(v) = android_id {
                identity.android_id = v;
            }
            if let Some(v) = locale {
                identity.locale = v;
            }
            if let Some(v) = timezone {
                identity.timezone = v;
            }
            if let Some(v) = width {
                identity.screen_width = v;
            }
            if let Some(v) = height {
                identity.screen_height = v;
            }
            if let Some(v) = dpi {
                identity.density_dpi = v;
            }
            client.set_identity(&instance, identity.clone()).await?;
            if as_json {
                print_json(&json!({ "ok": true, "instance": instance, "identity": identity }))?;
            } else {
                println!(
                    "Updated identity for '{}' ({} {}, serial={}, {}x{}@{}dpi)",
                    instance,
                    identity.manufacturer,
                    identity.model,
                    identity.serial,
                    identity.screen_width,
                    identity.screen_height,
                    identity.density_dpi
                );
            }
        }
    }
    Ok(())
}

async fn handle_debug(
    client: &ZydraClient,
    action: DebugAction,
    as_json: bool,
) -> ZydraResult<()> {
    match action {
        DebugAction::Logcat { instance, limit } => {
            let logs = client.logcat(&instance, limit).await?;
            if as_json {
                emit_json!(&logs)?;
            } else {
                for entry in logs {
                    println!(
                        "{} {}/{} ({}): {}",
                        entry.timestamp_ms,
                        entry.level.short_char(),
                        entry.tag,
                        entry.pid,
                        entry.message
                    );
                }
            }
        }
        DebugAction::Http { instance, limit } => {
            let traffic = client.http_traffic(&instance, limit).await?;
            if as_json {
                emit_json!(&traffic)?;
            } else if traffic.is_empty() {
                println!("No HTTP traffic captured for '{}'", instance);
            } else {
                println!(
                    "{:<7} {:<6} {:<8} {:<8} {}",
                    "METHOD", "STATUS", "MS", "TLS", "URL"
                );
                for t in traffic {
                    println!(
                        "{:<7} {:<6} {:<8} {:<8} {}",
                        t.method,
                        t.status_code,
                        t.duration_ms,
                        if t.tls_intercepted { "mitm" } else { "plain" },
                        t.url
                    );
                }
            }
        }
        DebugAction::HookAdd {
            instance,
            id,
            class_name,
            method_name,
            descriptor,
            kind,
            value,
            disabled,
        } => {
            let hook = HookSpec {
                id: id.clone(),
                class_name,
                method_name,
                descriptor,
                hook: kind.into_hook_kind(value)?,
                enabled: !disabled,
            };
            client.add_hook(&instance, hook.clone()).await?;
            if as_json {
                print_json(&json!({ "ok": true, "instance": instance, "hook": hook }))?;
            } else {
                println!(
                    "Installed hook '{}' on {}.{} (instance '{}')",
                    hook.id, hook.class_name, hook.method_name, instance
                );
            }
        }
        DebugAction::HookRemove { instance, hook_id } => {
            client.remove_hook(&instance, &hook_id).await?;
            emit_ok(
                as_json,
                &format!("Removed hook '{}' from '{}'", hook_id, instance),
            )?;
        }
        DebugAction::Hooks { instance } => {
            let hooks = client.list_hooks(&instance).await?;
            if as_json {
                emit_json!(&hooks)?;
            } else if hooks.is_empty() {
                println!("No hooks registered on '{}'", instance);
            } else {
                for h in hooks {
                    println!(
                        "{} [{}] {}.{} -> {:?}",
                        h.id,
                        if h.enabled { "enabled" } else { "disabled" },
                        h.class_name,
                        h.method_name,
                        h.hook
                    );
                }
            }
        }
        DebugAction::Privileged { instance, enabled } => {
            client.set_privileged(&instance, enabled).await?;
            if as_json {
                print_json(&json!({ "ok": true, "instance": instance, "enabled": enabled }))?;
            } else {
                println!(
                    "Privileged (su) mode {} for '{}'",
                    if enabled { "enabled" } else { "disabled" },
                    instance
                );
            }
        }
    }
    Ok(())
}

fn emit_ok(as_json: bool, msg: &str) -> ZydraResult<()> {
    if as_json {
        print_json(&json!({ "ok": true, "message": msg }))
    } else {
        println!("{}", msg);
        Ok(())
    }
}

fn validate_orientation(degrees: u16) -> ZydraResult<()> {
    match degrees {
        0 | 90 | 180 | 270 => Ok(()),
        _ => Err(ZydraError::Usage(format!(
            "invalid orientation {}°; expected 0, 90, 180, or 270",
            degrees
        ))),
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn print_instance_detail(p: &InstanceProfile) {
    println!("Instance '{}' ({})", p.name, p.id);
    println!("  status:     {}", status_label(p.status));
    println!("  created:    {}", p.created_at.to_rfc3339());
    println!("  model:      {} ({})", p.identity.model, p.identity.manufacturer);
    println!(
        "  android:    {} (API {}, ABI {})",
        p.identity.release, p.identity.sdk_int, p.identity.abi
    );
    println!(
        "  display:    {}x{} @ {}dpi",
        p.identity.screen_width, p.identity.screen_height, p.identity.density_dpi
    );
    println!("  serial:     {}", p.identity.serial);
    println!("  android_id: {}", p.identity.android_id);
    println!("  adb port:   {:?}", p.adb_port);
    println!("  jdwp port:  {:?}", p.jdwp_port);
    println!(
        "  limits:     max_ram={} MB, gc_heap={} MB, fds={}",
        p.limits.max_ram_mb, p.limits.gc_heap_mb, p.limits.max_open_fds
    );
    println!("  privileged: {}", p.privileged_mode);
    println!("  packages:   {}", p.installed_packages.len());
    println!("  rootfs:     {}", p.rootfs_dir.display());
}

fn print_ui_tree(node: &UiNode, depth: usize) {
    let indent = "  ".repeat(depth);
    println!(
        "{}{} id={} text={:?} bounds=[{},{}][{},{}] clickable={}",
        indent,
        node.class_name,
        node.resource_id,
        node.text,
        node.bounds.left,
        node.bounds.top,
        node.bounds.right,
        node.bounds.bottom,
        node.clickable
    );
    for child in &node.children {
        print_ui_tree(child, depth + 1);
    }
}
