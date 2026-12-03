//! Virtual Android Shell executor translating standard ADB shell commands
//! (`am`, `pm`, `input`, `screencap`, `uiautomator`, `getprop`/`setprop`,
//! `dumpsys`, `logcat`, `ls`/`cat`/`rm`/`ps`/`settings`/`id`/`uname`/`wm`)
//! against `InstanceController` and the instance's jailed rootfs.

use crate::{resolve_jailed_path, AdbBridgeState};
use base64::Engine as _;
use std::collections::BTreeMap;
use std::sync::Arc;
use zydra_abi::InstanceController;
use zydra_types::{InputEvent, InstanceProfile, InstanceStatus, ZydraResult};

/// Execute a virtual Android shell command line and return stdout bytes.
pub async fn execute_shell_command(
    controller: &Arc<dyn InstanceController>,
    state: &Arc<AdbBridgeState>,
    profile: &InstanceProfile,
    raw_cmd: &str,
) -> ZydraResult<Vec<u8>> {
    let trimmed = raw_cmd.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    let segments = split_command_chain(trimmed);
    let mut output = Vec::new();
    for segment in segments {
        let seg = segment.trim();
        if seg.is_empty() {
            continue;
        }
        let chunk = execute_single_command(controller, state, profile, seg).await?;
        output.extend_from_slice(&chunk);
    }
    Ok(output)
}

async fn execute_single_command(
    controller: &Arc<dyn InstanceController>,
    state: &Arc<AdbBridgeState>,
    profile: &InstanceProfile,
    cmd: &str,
) -> ZydraResult<Vec<u8>> {
    let tokens = shell_split(cmd);
    if tokens.is_empty() {
        return Ok(Vec::new());
    }

    let head = tokens[0].as_str();
    let args = &tokens[1..];

    match head {
        "getprop" => Ok(handle_getprop(state, profile, args).into_bytes()),
        "setprop" => Ok(handle_setprop(state, profile, args).into_bytes()),
        "am" => handle_am(controller, profile, args).await,
        "pm" => handle_pm(controller, profile, args).await,
        "input" => handle_input(controller, profile, args).await,
        "screencap" => handle_screencap(controller, profile, args).await,
        "uiautomator" => handle_uiautomator(controller, profile, args).await,
        "dumpsys" => handle_dumpsys(controller, profile, args).await,
        "logcat" => handle_logcat(controller, profile, args).await,
        "ls" => Ok(handle_ls(profile, args).into_bytes()),
        "cat" => Ok(handle_cat(profile, args)),
        "rm" => Ok(handle_rm(profile, args).into_bytes()),
        "mkdir" => Ok(handle_mkdir(profile, args).into_bytes()),
        "touch" => Ok(handle_touch(profile, args).into_bytes()),
        "echo" => Ok(format!("{}\n", args.join(" ")).into_bytes()),
        "ps" => handle_ps(controller, profile).await,
        "settings" => Ok(handle_settings(state, profile, args).into_bytes()),
        "id" => Ok(handle_id(profile).into_bytes()),
        "uname" => Ok(handle_uname(args).into_bytes()),
        "wm" => Ok(handle_wm(profile, args).into_bytes()),
        "pwd" => Ok(b"/\n".to_vec()),
        "true" => Ok(Vec::new()),
        "exit" => Ok(Vec::new()),
        unknown => Ok(format!("/system/bin/sh: {}: inaccessible or not found\n", unknown)
            .into_bytes()),
    }
}

fn default_properties(profile: &InstanceProfile) -> BTreeMap<String, String> {
    let id = &profile.identity;
    let booted = if matches!(
        profile.status,
        InstanceStatus::Running | InstanceStatus::Headless
    ) {
        "1"
    } else {
        "0"
    };
    let mut map = BTreeMap::new();
    map.insert("ro.build.version.sdk".into(), id.sdk_int.to_string());
    map.insert("ro.build.version.release".into(), id.release.clone());
    map.insert("ro.build.id".into(), id.build_id.clone());
    map.insert("ro.build.fingerprint".into(), id.fingerprint.clone());
    map.insert("ro.product.model".into(), id.model.clone());
    map.insert("ro.product.manufacturer".into(), id.manufacturer.clone());
    map.insert("ro.product.brand".into(), id.brand.clone());
    map.insert("ro.product.device".into(), id.device.clone());
    map.insert("ro.product.name".into(), id.product.clone());
    map.insert("ro.product.cpu.abi".into(), id.abi.clone());
    map.insert("ro.product.cpu.abilist".into(), id.abi.clone());
    map.insert("ro.serialno".into(), id.serial.clone());
    map.insert("ro.boot.serialno".into(), id.serial.clone());
    map.insert("persist.sys.locale".into(), id.locale.clone());
    map.insert("persist.sys.timezone".into(), id.timezone.clone());
    map.insert("sys.boot_completed".into(), booted.into());
    map.insert("ro.zydra.instance.id".into(), profile.id.to_string());
    map.insert("ro.zydra.instance.name".into(), profile.name.clone());
    map
}

fn handle_getprop(state: &Arc<AdbBridgeState>, profile: &InstanceProfile, args: &[String]) -> String {
    let mut props = default_properties(profile);
    for (k, v) in state.get_all_props(&profile.id) {
        props.insert(k, v);
    }

    if let Some(key) = args.first() {
        let val = props.get(key).cloned().unwrap_or_default();
        format!("{}\n", val)
    } else {
        let mut out = String::new();
        for (k, v) in props {
            out.push_str(&format!("[{}]: [{}]\n", k, v));
        }
        out
    }
}

fn handle_setprop(state: &Arc<AdbBridgeState>, profile: &InstanceProfile, args: &[String]) -> String {
    if args.len() < 2 {
        return "usage: setprop NAME VALUE\n".to_string();
    }
    state.set_prop(&profile.id, &args[0], &args[1]);
    String::new()
}

async fn handle_am(
    controller: &Arc<dyn InstanceController>,
    profile: &InstanceProfile,
    args: &[String],
) -> ZydraResult<Vec<u8>> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        return Ok(b"usage: am [start|force-stop] ...\n".to_vec());
    };
    match sub {
        "start" => {
            let mut component: Option<&str> = None;
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "-n" => {
                        if let Some(val) = args.get(i + 1) {
                            component = Some(val.as_str());
                            i += 2;
                            continue;
                        }
                    }
                    "-a" | "-d" | "-t" | "-c" | "--user" => {
                        i += 2;
                        continue;
                    }
                    "-W" | "-S" | "-D" => {
                        i += 1;
                        continue;
                    }
                    other if !other.starts_with('-') && component.is_none() => {
                        component = Some(other);
                    }
                    _ => {}
                }
                i += 1;
            }
            let Some(comp) = component else {
                return Ok(b"Error: missing component (-n pkg/activity)\n".to_vec());
            };
            let (pkg, act) = if let Some((p, a)) = comp.split_once('/') {
                let full_act = if a.starts_with('.') {
                    format!("{}{}", p, a)
                } else {
                    a.to_string()
                };
                (p.to_string(), Some(full_act))
            } else {
                (comp.to_string(), None)
            };
            controller
                .launch_package(profile.id.as_str(), &pkg, act.clone())
                .await?;
            let intent_cmp = act
                .map(|a| format!("{}/{}", pkg, a))
                .unwrap_or_else(|| pkg.clone());
            Ok(format!("Starting: Intent {{ cmp={} }}\n", intent_cmp).into_bytes())
        }
        "force-stop" => {
            if args.get(1).is_none() {
                return Ok(b"Error: missing package name\n".to_vec());
            }
            Ok(Vec::new())
        }
        _ => Ok(format!("Error: unknown am command '{}'\n", sub).into_bytes()),
    }
}

async fn handle_pm(
    controller: &Arc<dyn InstanceController>,
    profile: &InstanceProfile,
    args: &[String],
) -> ZydraResult<Vec<u8>> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        return Ok(b"usage: pm [list packages|path|clear|install|uninstall]\n".to_vec());
    };
    match sub {
        "list" => {
            let show_path = args.iter().any(|a| a == "-f");
            let filter = args
                .iter()
                .skip(2)
                .find(|a| !a.starts_with('-'))
                .map(|s| s.as_str());
            let packages = controller.list_packages(profile.id.as_str()).await?;
            let mut out = String::new();
            for pkg in packages {
                if let Some(f) = filter {
                    if !pkg.package_name.contains(f) {
                        continue;
                    }
                }
                if show_path {
                    out.push_str(&format!(
                        "package:{}/base.apk={}\n",
                        pkg.install_dir.display(),
                        pkg.package_name
                    ));
                } else {
                    out.push_str(&format!("package:{}\n", pkg.package_name));
                }
            }
            Ok(out.into_bytes())
        }
        "path" => {
            let Some(target) = args.get(1) else {
                return Ok(b"Error: missing package name\n".to_vec());
            };
            let packages = controller.list_packages(profile.id.as_str()).await?;
            if let Some(pkg) = packages.into_iter().find(|p| &p.package_name == target) {
                Ok(format!("package:{}/base.apk\n", pkg.install_dir.display()).into_bytes())
            } else {
                Ok(Vec::new())
            }
        }
        "clear" => {
            let Some(target) = args.get(1) else {
                return Ok(b"Error: missing package name\n".to_vec());
            };
            let data_dir = resolve_jailed_path(&profile.rootfs_dir, &format!("/data/data/{}", target));
            if data_dir.exists() {
                let _ = std::fs::remove_dir_all(&data_dir);
                let _ = std::fs::create_dir_all(&data_dir);
            }
            Ok(b"Success\n".to_vec())
        }
        "install" => {
            let apk_arg = args.iter().skip(1).find(|a| !a.starts_with('-'));
            let Some(apk_str) = apk_arg else {
                return Ok(b"Failure [INSTALL_FAILED_INVALID_URI]\n".to_vec());
            };
            let resolved = resolve_jailed_path(&profile.rootfs_dir, apk_str);
            let apk_path = if resolved.exists() {
                resolved
            } else {
                std::path::PathBuf::from(apk_str)
            };
            match controller
                .install_package(zydra_proto::InstallPackageParams {
                    instance: profile.id.to_string(),
                    apk_path,
                    grant_permissions: args.iter().any(|a| a == "-g"),
                })
                .await
            {
                Ok(_) => Ok(b"Success\n".to_vec()),
                Err(e) => Ok(format!("Failure [{}]\n", e).into_bytes()),
            }
        }
        "uninstall" => {
            let Some(pkg) = args.iter().skip(1).find(|a| !a.starts_with('-')) else {
                return Ok(b"Failure [DELETE_FAILED_INTERNAL_ERROR]\n".to_vec());
            };
            match controller.uninstall_package(profile.id.as_str(), pkg).await {
                Ok(()) => Ok(b"Success\n".to_vec()),
                Err(e) => Ok(format!("Failure [{}]\n", e).into_bytes()),
            }
        }
        _ => Ok(format!("Error: unknown pm command '{}'\n", sub).into_bytes()),
    }
}

async fn handle_input(
    controller: &Arc<dyn InstanceController>,
    profile: &InstanceProfile,
    args: &[String],
) -> ZydraResult<Vec<u8>> {
    // Allow optional source prefix like `input touchscreen tap x y`.
    let offset = match args.first().map(|s| s.as_str()) {
        Some("touchscreen" | "keyboard" | "mouse" | "dpad" | "stylus") => 1,
        _ => 0,
    };
    let sub_args = &args[offset..];
    let Some(action) = sub_args.first().map(|s| s.as_str()) else {
        return Ok(b"usage: input [tap|swipe|text|keyevent] ...\n".to_vec());
    };

    match action {
        "tap" => {
            if sub_args.len() < 3 {
                return Ok(b"usage: input tap <x> <y>\n".to_vec());
            }
            let x: f32 = sub_args[1].parse().unwrap_or(0.0);
            let y: f32 = sub_args[2].parse().unwrap_or(0.0);
            controller
                .send_input(profile.id.as_str(), InputEvent::Tap { x, y })
                .await?;
            Ok(Vec::new())
        }
        "swipe" => {
            if sub_args.len() < 5 {
                return Ok(b"usage: input swipe <x1> <y1> <x2> <y2> [duration_ms]\n".to_vec());
            }
            let x1: f32 = sub_args[1].parse().unwrap_or(0.0);
            let y1: f32 = sub_args[2].parse().unwrap_or(0.0);
            let x2: f32 = sub_args[3].parse().unwrap_or(0.0);
            let y2: f32 = sub_args[4].parse().unwrap_or(0.0);
            let duration_ms: u32 = sub_args
                .get(5)
                .and_then(|s| s.parse().ok())
                .unwrap_or(300);
            controller
                .send_input(
                    profile.id.as_str(),
                    InputEvent::Swipe {
                        x1,
                        y1,
                        x2,
                        y2,
                        duration_ms,
                    },
                )
                .await?;
            Ok(Vec::new())
        }
        "text" => {
            let raw = sub_args[1..].join(" ");
            let decoded = raw.replace("%s", " ");
            controller
                .send_input(profile.id.as_str(), InputEvent::Text { text: decoded })
                .await?;
            Ok(Vec::new())
        }
        "keyevent" => {
            let Some(key_tok) = sub_args.iter().skip(1).find(|a| !a.starts_with('-')) else {
                return Ok(b"usage: input keyevent <keycode>\n".to_vec());
            };
            let code = parse_keycode(key_tok);
            match code {
                3 => {
                    controller
                        .send_input(profile.id.as_str(), InputEvent::Home)
                        .await?;
                }
                4 => {
                    controller
                        .send_input(profile.id.as_str(), InputEvent::Back)
                        .await?;
                }
                187 => {
                    controller
                        .send_input(profile.id.as_str(), InputEvent::Recents)
                        .await?;
                }
                other => {
                    controller
                        .send_input(
                            profile.id.as_str(),
                            InputEvent::Key {
                                keycode: other,
                                down: true,
                            },
                        )
                        .await?;
                    controller
                        .send_input(
                            profile.id.as_str(),
                            InputEvent::Key {
                                keycode: other,
                                down: false,
                            },
                        )
                        .await?;
                }
            }
            Ok(Vec::new())
        }
        _ => Ok(format!("Error: Unknown command '{}'\n", action).into_bytes()),
    }
}

fn parse_keycode(tok: &str) -> i32 {
    if let Ok(n) = tok.parse::<i32>() {
        return n;
    }
    match tok.to_ascii_uppercase().as_str() {
        "KEYCODE_HOME" | "HOME" => 3,
        "KEYCODE_BACK" | "BACK" => 4,
        "KEYCODE_POWER" | "POWER" => 26,
        "KEYCODE_ENTER" | "ENTER" => 66,
        "KEYCODE_DEL" | "DEL" => 67,
        "KEYCODE_MENU" | "MENU" => 82,
        "KEYCODE_APP_SWITCH" | "APP_SWITCH" => 187,
        "KEYCODE_VOLUME_UP" => 24,
        "KEYCODE_VOLUME_DOWN" => 25,
        _ => 0,
    }
}

async fn handle_screencap(
    controller: &Arc<dyn InstanceController>,
    profile: &InstanceProfile,
    args: &[String],
) -> ZydraResult<Vec<u8>> {
    let capture = controller.capture_screen(profile.id.as_str()).await?;
    let png_bytes = base64::engine::general_purpose::STANDARD
        .decode(&capture.png_base64)
        .unwrap_or_default();

    let out_path = args.iter().find(|a| !a.starts_with('-'));
    if let Some(android_path) = out_path {
        let host = resolve_jailed_path(&profile.rootfs_dir, android_path);
        if let Some(parent) = host.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&host, &png_bytes)?;
        Ok(Vec::new())
    } else {
        Ok(png_bytes)
    }
}

async fn handle_uiautomator(
    controller: &Arc<dyn InstanceController>,
    profile: &InstanceProfile,
    args: &[String],
) -> ZydraResult<Vec<u8>> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("");
    if sub != "dump" {
        return Ok(b"Usage: uiautomator dump [file]\n".to_vec());
    }
    let tree = controller.dump_ui_tree(profile.id.as_str()).await?;
    let xml = tree.to_uiautomator_xml();

    let target = args
        .iter()
        .skip(1)
        .find(|a| !a.starts_with('-'))
        .map(|s| s.as_str())
        .unwrap_or("/sdcard/window_dump.xml");

    if target == "/dev/stdout" || target == "-" {
        return Ok(xml.into_bytes());
    }

    let host = resolve_jailed_path(&profile.rootfs_dir, target);
    if let Some(parent) = host.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&host, xml.as_bytes())?;
    Ok(format!("UI hierchary dumped to: {}\n", target).into_bytes())
}

async fn handle_dumpsys(
    controller: &Arc<dyn InstanceController>,
    profile: &InstanceProfile,
    args: &[String],
) -> ZydraResult<Vec<u8>> {
    let service = args.first().map(|s| s.as_str()).unwrap_or("summary");
    let metrics = controller.instance_metrics(profile.id.as_str()).await?;
    let text = match service {
        "battery" => format!(
            "Current Battery Service state:\n  AC powered: {}\n  level: {}\n  scale: 100\n  temperature: {}\n",
            profile.sensors.battery_charging,
            profile.sensors.battery_level,
            (profile.sensors.battery_temp_c * 10.0) as i32
        ),
        "window" | "display" => format!(
            "WINDOW MANAGER DISPLAY CONTENTS\n  mDisplayWidth={} mDisplayHeight={} mDensityDpi={}\n  mCurrentRotation={}\n",
            profile.identity.screen_width,
            profile.identity.screen_height,
            profile.identity.density_dpi,
            profile.sensors.orientation_deg / 90
        ),
        "meminfo" => format!(
            "Total PSS: {:.0}K\nGC Heap: {:.0}K\nMax RAM Limit: {}MB\n",
            metrics.rss_mb * 1024.0,
            metrics.gc_heap_mb * 1024.0,
            profile.limits.max_ram_mb
        ),
        "package" => {
            let pkgs = controller.list_packages(profile.id.as_str()).await?;
            let mut s = String::from("Packages:\n");
            for p in pkgs {
                s.push_str(&format!(
                    "  Package [{}] versionName={} versionCode={}\n",
                    p.package_name, p.version_name, p.version_code
                ));
            }
            s
        }
        _ => format!(
            "Zydra Instance: {} ({})\nStatus: {:?}\nScreen: {}x{} @{}dpi\nPID: {:?}\nRSS: {:.1}MB\n",
            profile.name,
            profile.id,
            profile.status,
            profile.identity.screen_width,
            profile.identity.screen_height,
            profile.identity.density_dpi,
            metrics.pid,
            metrics.rss_mb
        ),
    };
    Ok(text.into_bytes())
}

async fn handle_logcat(
    controller: &Arc<dyn InstanceController>,
    profile: &InstanceProfile,
    args: &[String],
) -> ZydraResult<Vec<u8>> {
    let mut limit = 200usize;
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "-t" {
            if let Some(n) = args.get(i + 1).and_then(|s| s.parse::<usize>().ok()) {
                limit = n;
                i += 2;
                continue;
            }
        }
        i += 1;
    }

    let entries = controller.logcat(profile.id.as_str(), limit).await?;
    let mut out = String::new();
    for entry in entries {
        out.push_str(&format!(
            "{} {:5} {:5} {} {}: {}\n",
            entry.timestamp_ms,
            entry.pid,
            entry.tid,
            entry.level.short_char(),
            entry.tag,
            entry.message
        ));
    }
    Ok(out.into_bytes())
}

fn handle_ls(profile: &InstanceProfile, args: &[String]) -> String {
    let long = args.iter().any(|a| a.starts_with('-') && a.contains('l'));
    let path_arg = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(|s| s.as_str())
        .unwrap_or("/");
    let host = resolve_jailed_path(&profile.rootfs_dir, path_arg);
    if !host.exists() {
        return format!("ls: {}: No such file or directory\n", path_arg);
    }
    if host.is_file() {
        let size = std::fs::metadata(&host).map(|m| m.len()).unwrap_or(0);
        return if long {
            format!("-rw-r--r-- 1 shell shell {:>8} {}\n", size, path_arg)
        } else {
            format!("{}\n", path_arg)
        };
    }

    let Ok(rd) = std::fs::read_dir(&host) else {
        return format!("ls: {}: Permission denied\n", path_arg);
    };
    let mut entries: Vec<(String, bool, u64)> = rd
        .flatten()
        .map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let meta = e.metadata().ok();
            let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            let size = meta.map(|m| m.len()).unwrap_or(0);
            (name, is_dir, size)
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = String::new();
    for (name, is_dir, size) in entries {
        if long {
            let mode = if is_dir { "drwxr-xr-x" } else { "-rw-r--r--" };
            out.push_str(&format!("{} 1 shell shell {:>8} {}\n", mode, size, name));
        } else {
            out.push_str(&format!("{}\n", name));
        }
    }
    out
}

fn handle_cat(profile: &InstanceProfile, args: &[String]) -> Vec<u8> {
    if args.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for arg in args {
        let host = resolve_jailed_path(&profile.rootfs_dir, arg);
        match std::fs::read(&host) {
            Ok(bytes) => out.extend_from_slice(&bytes),
            Err(_) => out.extend_from_slice(
                format!("cat: {}: No such file or directory\n", arg).as_bytes(),
            ),
        }
    }
    out
}

fn handle_rm(profile: &InstanceProfile, args: &[String]) -> String {
    let recursive = args.iter().any(|a| a.starts_with('-') && a.contains('r'));
    let force = args.iter().any(|a| a.starts_with('-') && a.contains('f'));
    let mut out = String::new();
    for arg in args.iter().filter(|a| !a.starts_with('-')) {
        let host = resolve_jailed_path(&profile.rootfs_dir, arg);
        if host == profile.rootfs_dir {
            out.push_str("rm: cannot remove root directory '/'\n");
            continue;
        }
        if !host.exists() {
            if !force {
                out.push_str(&format!("rm: {}: No such file or directory\n", arg));
            }
            continue;
        }
        let res = if host.is_dir() {
            if recursive {
                std::fs::remove_dir_all(&host)
            } else {
                std::fs::remove_dir(&host)
            }
        } else {
            std::fs::remove_file(&host)
        };
        if let Err(err) = res {
            if !force {
                out.push_str(&format!("rm: {}: {}\n", arg, err));
            }
        }
    }
    out
}

fn handle_mkdir(profile: &InstanceProfile, args: &[String]) -> String {
    let parents = args.iter().any(|a| a.starts_with('-') && a.contains('p'));
    let mut out = String::new();
    for arg in args.iter().filter(|a| !a.starts_with('-')) {
        let host = resolve_jailed_path(&profile.rootfs_dir, arg);
        let res = if parents {
            std::fs::create_dir_all(&host)
        } else {
            std::fs::create_dir(&host)
        };
        if let Err(err) = res {
            out.push_str(&format!("mkdir: {}: {}\n", arg, err));
        }
    }
    out
}

fn handle_touch(profile: &InstanceProfile, args: &[String]) -> String {
    for arg in args.iter().filter(|a| !a.starts_with('-')) {
        let host = resolve_jailed_path(&profile.rootfs_dir, arg);
        if let Some(parent) = host.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if !host.exists() {
            let _ = std::fs::write(&host, b"");
        }
    }
    String::new()
}

async fn handle_ps(
    controller: &Arc<dyn InstanceController>,
    profile: &InstanceProfile,
) -> ZydraResult<Vec<u8>> {
    let metrics = controller.instance_metrics(profile.id.as_str()).await?;
    let mut out = String::from("USER           PID  PPID     VSZ    RSS WCHAN  ADDR S NAME\n");
    out.push_str("root             1     0   12000   2048 0         0 S init\n");
    if let Some(pid) = metrics.pid {
        out.push_str(&format!(
            "u0_a100      {:5}     1  {:6} {:6} 0         0 S zydra-worker\n",
            pid,
            (metrics.rss_mb * 2048.0) as u64,
            (metrics.rss_mb * 1024.0) as u64
        ));
    }
    Ok(out.into_bytes())
}

fn handle_settings(state: &Arc<AdbBridgeState>, profile: &InstanceProfile, args: &[String]) -> String {
    if args.len() < 3 {
        return "usage: settings [get|put] <namespace> <key> [value]\n".to_string();
    }
    let op = args[0].as_str();
    let ns = args[1].as_str();
    let key = args[2].as_str();
    let composite = format!("{}:{}", ns, key);
    match op {
        "get" => {
            if let Some(v) = state.get_setting(&profile.id, &composite) {
                return format!("{}\n", v);
            }
            if ns == "secure" && key == "android_id" {
                return format!("{}\n", profile.identity.android_id);
            }
            "null\n".to_string()
        }
        "put" => {
            let val = args.get(3).map(|s| s.as_str()).unwrap_or("");
            state.set_setting(&profile.id, &composite, val);
            String::new()
        }
        _ => format!("Invalid command: {}\n", op),
    }
}

fn handle_id(profile: &InstanceProfile) -> String {
    if profile.privileged_mode {
        "uid=0(root) gid=0(root) groups=0(root) context=u:r:su:s0\n".to_string()
    } else {
        "uid=2000(shell) gid=2000(shell) groups=2000(shell),1004(input),1007(log),1011(adb) context=u:r:shell:s0\n".to_string()
    }
}

fn handle_uname(args: &[String]) -> String {
    let flag = args.first().map(|s| s.as_str()).unwrap_or("-s");
    match flag {
        "-a" => "Linux localhost 6.1.0-zydra #1 SMP PREEMPT aarch64 Android\n".to_string(),
        "-m" => "aarch64\n".to_string(),
        "-r" => "6.1.0-zydra\n".to_string(),
        "-n" => "localhost\n".to_string(),
        _ => "Linux\n".to_string(),
    }
}

fn handle_wm(profile: &InstanceProfile, args: &[String]) -> String {
    match args.first().map(|s| s.as_str()) {
        Some("size") => format!(
            "Physical size: {}x{}\n",
            profile.identity.screen_width, profile.identity.screen_height
        ),
        Some("density") => format!("Physical density: {}\n", profile.identity.density_dpi),
        _ => "usage: wm [size|density]\n".to_string(),
    }
}

fn split_command_chain(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '\'' if !in_double => {
                in_single = !in_single;
                cur.push(ch);
            }
            '"' if !in_single => {
                in_double = !in_double;
                cur.push(ch);
            }
            ';' if !in_single && !in_double => {
                parts.push(std::mem::take(&mut cur));
            }
            '&' if !in_single && !in_double && chars.get(i + 1) == Some(&'&') => {
                parts.push(std::mem::take(&mut cur));
                i += 1;
            }
            _ => cur.push(ch),
        }
        i += 1;
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts
}

fn shell_split(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    for ch in input.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' if !in_single => escaped = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            c if c.is_whitespace() && !in_single && !in_double => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}
