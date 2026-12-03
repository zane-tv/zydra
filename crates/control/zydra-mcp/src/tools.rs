//! MCP tool definitions (with complete JSON Schema `inputSchema`) and execution dispatch.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use zydra_abi::InstanceController;
use zydra_proto::{
    CloneInstanceParams, CreateInstanceParams, InstallPackageParams, LeaseAcquireParams,
    StartInstanceParams,
};
use zydra_types::{
    GpsPoint, HookKind, HookSpec, InputEvent, LaunchMode, NetworkProfile, ProxyKind,
    ResourceLimits, ZydraError, ZydraResult,
};

/// Return the full catalog of Zydra MCP tool descriptors.
pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "instance_list",
            "description": "List all Zydra virtual Android device instances and their status.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        json!({
            "name": "instance_create",
            "description": "Create a new virtual Android 14 device instance.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Unique case-insensitive instance name." },
                    "max_ram_mb": { "type": "integer", "minimum": 128, "description": "Optional per-instance RAM limit in MB." },
                    "gc_heap_mb": { "type": "integer", "minimum": 64, "description": "Optional DEX VM GC heap limit in MB." }
                },
                "required": ["name"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "instance_start",
            "description": "Start a virtual Android instance in mini_launcher, direct_apk, or headless mode.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." },
                    "mode": { "type": "string", "enum": ["mini_launcher", "direct_apk", "headless"], "default": "mini_launcher" },
                    "package": { "type": "string", "description": "Android package name for direct_apk or headless launch." },
                    "activity": { "type": "string", "description": "Optional fully-qualified activity name for direct_apk." },
                    "force": { "type": "boolean", "default": false, "description": "Override global RAM budget guard." }
                },
                "required": ["instance"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "instance_stop",
            "description": "Stop a running virtual Android instance.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." }
                },
                "required": ["instance"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "instance_clone",
            "description": "Clone an existing virtual Android instance (APFS CoW when available).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "source": { "type": "string", "description": "Source instance ID or name." },
                    "new_name": { "type": "string", "description": "Unique name for the cloned instance." }
                },
                "required": ["source", "new_name"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "instance_delete",
            "description": "Permanently delete a virtual Android instance and its rootfs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." }
                },
                "required": ["instance"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "instance_lease",
            "description": "Acquire an ephemeral leased virtual Android instance for an AI agent session.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "holder": { "type": "string", "description": "Identifier of the agent or workflow leasing the device." },
                    "source_instance": { "type": "string", "description": "Optional golden instance ID or name to clone." },
                    "ttl_seconds": { "type": "integer", "minimum": 1, "description": "Lease TTL in seconds (default 300)." },
                    "headless": { "type": "boolean", "default": true, "description": "Boot leased instance headless." }
                },
                "required": ["holder"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "instance_release_lease",
            "description": "Release a lease and automatically clean up its ephemeral instance.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "lease_id": { "type": "string", "description": "Lease ID returned by instance_lease." }
                },
                "required": ["lease_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "package_install",
            "description": "Install an APK file onto a virtual Android instance.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." },
                    "apk_path": { "type": "string", "description": "Absolute host path to the APK file." },
                    "grant_permissions": { "type": "boolean", "default": true }
                },
                "required": ["instance", "apk_path"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "package_launch",
            "description": "Launch an installed Android package/activity inside a running instance.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." },
                    "package": { "type": "string", "description": "Android package name." },
                    "activity": { "type": "string", "description": "Optional activity name." }
                },
                "required": ["instance", "package"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "screen_capture",
            "description": "Capture the current screen of a running instance as a PNG image.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." }
                },
                "required": ["instance"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "ui_tree",
            "description": "Dump the accessibility/view hierarchy tree (JSON or uiautomator XML) of a running instance.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." },
                    "format": { "type": "string", "enum": ["json", "xml"], "default": "json" }
                },
                "required": ["instance"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "input_tap",
            "description": "Tap the screen at pixel coordinates (x, y).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." },
                    "x": { "type": "number", "description": "Horizontal coordinate in pixels." },
                    "y": { "type": "number", "description": "Vertical coordinate in pixels." }
                },
                "required": ["instance", "x", "y"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "input_swipe",
            "description": "Perform a swipe gesture from (x1, y1) to (x2, y2).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." },
                    "x1": { "type": "number" },
                    "y1": { "type": "number" },
                    "x2": { "type": "number" },
                    "y2": { "type": "number" },
                    "duration_ms": { "type": "integer", "minimum": 1, "default": 300 }
                },
                "required": ["instance", "x1", "y1", "x2", "y2"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "input_type",
            "description": "Type text into the focused field on the virtual device.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." },
                    "text": { "type": "string", "description": "UTF-8 text to input." }
                },
                "required": ["instance", "text"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "input_key",
            "description": "Send an Android key event (keycode integer or named key: back, home, recents, enter).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." },
                    "keycode": { "type": "integer", "description": "Android KeyEvent keycode." },
                    "key": { "type": "string", "enum": ["back", "home", "recents", "enter"], "description": "Named navigation key shortcut." }
                },
                "required": ["instance"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "logcat",
            "description": "Fetch recent Android logcat entries from an instance.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." },
                    "limit": { "type": "integer", "minimum": 1, "default": 100 }
                },
                "required": ["instance"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "http_traffic",
            "description": "Fetch recent intercepted HTTP/HTTPS traffic entries from an instance.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." },
                    "limit": { "type": "integer", "minimum": 1, "default": 100 }
                },
                "required": ["instance"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "set_gps",
            "description": "Update the simulated GPS coordinates of a virtual Android instance.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." },
                    "latitude": { "type": "number" },
                    "longitude": { "type": "number" },
                    "altitude_m": { "type": "number", "default": 15.0 },
                    "speed_mps": { "type": "number", "default": 0.0 },
                    "bearing_deg": { "type": "number", "default": 0.0 },
                    "accuracy_m": { "type": "number", "default": 5.0 }
                },
                "required": ["instance", "latitude", "longitude"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "set_network",
            "description": "Configure proxy, MITM inspection, SSL pinning bypass, offline mode, and throttling for an instance.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." },
                    "proxy_kind": { "type": "string", "enum": ["none", "http", "https", "socks5"], "default": "none" },
                    "proxy_host": { "type": "string" },
                    "proxy_port": { "type": "integer" },
                    "mitm_enabled": { "type": "boolean", "default": false },
                    "ssl_pinning_bypass": { "type": "boolean", "default": false },
                    "offline": { "type": "boolean", "default": false },
                    "latency_ms": { "type": "integer", "minimum": 0, "default": 0 },
                    "bandwidth_kbps": { "type": "integer", "minimum": 1 }
                },
                "required": ["instance"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "add_hook",
            "description": "Install a runtime DEX method hook (trace, return override, or SSL pinning bypass).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "instance": { "type": "string", "description": "Instance ID or name." },
                    "id": { "type": "string", "description": "Unique hook identifier." },
                    "class_name": { "type": "string", "description": "Target Java/Kotlin class name." },
                    "method_name": { "type": "string", "description": "Target method name." },
                    "descriptor": { "type": "string", "description": "Optional DEX method descriptor." },
                    "kind": { "type": "string", "enum": ["trace", "return_bool", "return_int", "return_null", "return_string", "ssl_pinning_bypass"] },
                    "value": { "description": "Return override value when kind is return_bool, return_int, or return_string." },
                    "enabled": { "type": "boolean", "default": true }
                },
                "required": ["instance", "id", "class_name", "method_name", "kind"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "ram_budget",
            "description": "Check host RAM budget, current usage, and recommended instance headroom.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
    ]
}

fn req_str<'a>(args: &'a Value, key: &str) -> ZydraResult<&'a str> {
    args.get(key)
        .and_then(|v| v.as_str())
        .ok_or_else(|| ZydraError::Usage(format!("missing required string parameter '{}'", key)))
}

fn req_f64(args: &Value, key: &str) -> ZydraResult<f64> {
    args.get(key)
        .and_then(|v| v.as_f64())
        .ok_or_else(|| ZydraError::Usage(format!("missing required numeric parameter '{}'", key)))
}

fn text_result(val: Value) -> Value {
    let text = serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

/// Execute an MCP tool call and return an MCP `CallToolResult` JSON object.
/// Returns `Err` only for unknown tool names (mapped to JSON-RPC `-32602`).
pub async fn call_tool(
    controller: &Arc<dyn InstanceController>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    let exec = execute_tool_inner(controller, name, args).await;
    match exec {
        Ok(Some(result)) => Ok(result),
        Ok(None) => Err(format!("unknown tool '{}'", name)),
        Err(err) => Ok(json!({
            "content": [{
                "type": "text",
                "text": format!("[{}] {}", err.error_code(), err)
            }],
            "isError": true
        })),
    }
}

async fn execute_tool_inner(
    controller: &Arc<dyn InstanceController>,
    name: &str,
    args: &Value,
) -> ZydraResult<Option<Value>> {
    let out = match name {
        "instance_list" => {
            let list = controller.list_instances().await?;
            text_result(serde_json::to_value(list).unwrap_or_default())
        }
        "instance_create" => {
            let inst_name = req_str(args, "name")?.to_string();
            let limits = if args.get("max_ram_mb").is_some() || args.get("gc_heap_mb").is_some() {
                let mut l = ResourceLimits::default();
                if let Some(m) = args.get("max_ram_mb").and_then(|v| v.as_u64()) {
                    l.max_ram_mb = m as u32;
                }
                if let Some(g) = args.get("gc_heap_mb").and_then(|v| v.as_u64()) {
                    l.gc_heap_mb = g as u32;
                }
                Some(l)
            } else {
                None
            };
            let profile = controller
                .create_instance(CreateInstanceParams {
                    name: inst_name,
                    identity: None,
                    network: None,
                    limits,
                })
                .await?;
            text_result(serde_json::to_value(profile).unwrap_or_default())
        }
        "instance_start" => {
            let instance = req_str(args, "instance")?.to_string();
            let mode = args
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("mini_launcher");
            let package = args
                .get("package")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let activity = args
                .get("activity")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let launch_mode = match mode {
                "direct_apk" => LaunchMode::DirectApk {
                    package: package.ok_or_else(|| {
                        ZydraError::Usage("'package' is required when mode is 'direct_apk'".into())
                    })?,
                    activity,
                },
                "headless" => LaunchMode::Headless { package },
                "mini_launcher" => LaunchMode::MiniLauncher,
                other => {
                    return Err(ZydraError::Usage(format!(
                        "unsupported launch mode '{}'",
                        other
                    )))
                }
            };
            let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
            let profile = controller
                .start_instance(StartInstanceParams {
                    instance,
                    launch_mode,
                    force,
                })
                .await?;
            text_result(serde_json::to_value(profile).unwrap_or_default())
        }
        "instance_stop" => {
            let instance = req_str(args, "instance")?;
            controller.stop_instance(instance).await?;
            text_result(json!({ "stopped": true, "instance": instance }))
        }
        "instance_clone" => {
            let source = req_str(args, "source")?.to_string();
            let new_name = req_str(args, "new_name")?.to_string();
            let cloned = controller
                .clone_instance(CloneInstanceParams { source, new_name })
                .await?;
            text_result(serde_json::to_value(cloned).unwrap_or_default())
        }
        "instance_delete" => {
            let instance = req_str(args, "instance")?;
            controller.delete_instance(instance).await?;
            text_result(json!({ "deleted": true, "instance": instance }))
        }
        "instance_lease" => {
            let holder = req_str(args, "holder")?.to_string();
            let source_instance = args
                .get("source_instance")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let ttl_seconds = args.get("ttl_seconds").and_then(|v| v.as_u64());
            let headless = args
                .get("headless")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let lease = controller
                .acquire_lease(LeaseAcquireParams {
                    holder,
                    source_instance,
                    ttl_seconds,
                    headless,
                })
                .await?;
            text_result(serde_json::to_value(lease).unwrap_or_default())
        }
        "instance_release_lease" => {
            let lease_id = req_str(args, "lease_id")?;
            controller.release_lease(lease_id).await?;
            text_result(json!({ "released": true, "lease_id": lease_id }))
        }
        "package_install" => {
            let instance = req_str(args, "instance")?.to_string();
            let apk_path = PathBuf::from(req_str(args, "apk_path")?);
            let grant_permissions = args
                .get("grant_permissions")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let pkg = controller
                .install_package(InstallPackageParams {
                    instance,
                    apk_path,
                    grant_permissions,
                })
                .await?;
            text_result(serde_json::to_value(pkg).unwrap_or_default())
        }
        "package_launch" => {
            let instance = req_str(args, "instance")?;
            let package = req_str(args, "package")?;
            let activity = args
                .get("activity")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            controller
                .launch_package(instance, package, activity)
                .await?;
            text_result(json!({ "launched": true, "instance": instance, "package": package }))
        }
        "screen_capture" => {
            let instance = req_str(args, "instance")?;
            let cap = controller.capture_screen(instance).await?;
            json!({
                "content": [
                    {
                        "type": "image",
                        "data": cap.png_base64,
                        "mimeType": "image/png"
                    },
                    {
                        "type": "text",
                        "text": format!("Captured {}x{} PNG screenshot from {}", cap.width, cap.height, instance)
                    }
                ],
                "isError": false
            })
        }
        "ui_tree" => {
            let instance = req_str(args, "instance")?;
            let format = args
                .get("format")
                .and_then(|v| v.as_str())
                .unwrap_or("json");
            let tree = controller.dump_ui_tree(instance).await?;
            if format == "xml" {
                json!({
                    "content": [{ "type": "text", "text": tree.to_uiautomator_xml() }],
                    "isError": false
                })
            } else {
                text_result(serde_json::to_value(tree).unwrap_or_default())
            }
        }
        "input_tap" => {
            let instance = req_str(args, "instance")?;
            let x = req_f64(args, "x")? as f32;
            let y = req_f64(args, "y")? as f32;
            controller
                .send_input(instance, InputEvent::Tap { x, y })
                .await?;
            text_result(json!({ "ok": true, "tap": [x, y] }))
        }
        "input_swipe" => {
            let instance = req_str(args, "instance")?;
            let x1 = req_f64(args, "x1")? as f32;
            let y1 = req_f64(args, "y1")? as f32;
            let x2 = req_f64(args, "x2")? as f32;
            let y2 = req_f64(args, "y2")? as f32;
            let duration_ms = args
                .get("duration_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(300) as u32;
            controller
                .send_input(
                    instance,
                    InputEvent::Swipe {
                        x1,
                        y1,
                        x2,
                        y2,
                        duration_ms,
                    },
                )
                .await?;
            text_result(json!({ "ok": true }))
        }
        "input_type" => {
            let instance = req_str(args, "instance")?;
            let text = req_str(args, "text")?.to_string();
            controller
                .send_input(instance, InputEvent::Text { text })
                .await?;
            text_result(json!({ "ok": true }))
        }
        "input_key" => {
            let instance = req_str(args, "instance")?;
            if let Some(key) = args.get("key").and_then(|v| v.as_str()) {
                match key {
                    "back" => controller.send_input(instance, InputEvent::Back).await?,
                    "home" => controller.send_input(instance, InputEvent::Home).await?,
                    "recents" => controller.send_input(instance, InputEvent::Recents).await?,
                    "enter" => {
                        controller
                            .send_input(
                                instance,
                                InputEvent::Key {
                                    keycode: 66,
                                    down: true,
                                },
                            )
                            .await?;
                        controller
                            .send_input(
                                instance,
                                InputEvent::Key {
                                    keycode: 66,
                                    down: false,
                                },
                            )
                            .await?;
                    }
                    other => {
                        return Err(ZydraError::Usage(format!("unsupported key '{}'", other)));
                    }
                }
            } else if let Some(code) = args.get("keycode").and_then(|v| v.as_i64()) {
                let kc = code as i32;
                controller
                    .send_input(
                        instance,
                        InputEvent::Key {
                            keycode: kc,
                            down: true,
                        },
                    )
                    .await?;
                controller
                    .send_input(
                        instance,
                        InputEvent::Key {
                            keycode: kc,
                            down: false,
                        },
                    )
                    .await?;
            } else {
                return Err(ZydraError::Usage(
                    "input_key requires either 'key' or 'keycode'".into(),
                ));
            }
            text_result(json!({ "ok": true }))
        }
        "logcat" => {
            let instance = req_str(args, "instance")?;
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(100) as usize;
            let entries = controller.logcat(instance, limit).await?;
            text_result(serde_json::to_value(entries).unwrap_or_default())
        }
        "http_traffic" => {
            let instance = req_str(args, "instance")?;
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(100) as usize;
            let entries = controller.http_traffic(instance, limit).await?;
            text_result(serde_json::to_value(entries).unwrap_or_default())
        }
        "set_gps" => {
            let instance = req_str(args, "instance")?;
            let gps = GpsPoint {
                latitude: req_f64(args, "latitude")?,
                longitude: req_f64(args, "longitude")?,
                altitude_m: args
                    .get("altitude_m")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(15.0),
                speed_mps: args
                    .get("speed_mps")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32,
                bearing_deg: args
                    .get("bearing_deg")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32,
                accuracy_m: args
                    .get("accuracy_m")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(5.0) as f32,
            };
            controller.set_gps(instance, gps).await?;
            text_result(json!({ "ok": true, "gps": gps }))
        }
        "set_network" => {
            let instance = req_str(args, "instance")?;
            let proxy_kind = match args
                .get("proxy_kind")
                .and_then(|v| v.as_str())
                .unwrap_or("none")
            {
                "none" => ProxyKind::None,
                "http" => ProxyKind::Http,
                "https" => ProxyKind::Https,
                "socks5" => ProxyKind::Socks5,
                other => {
                    return Err(ZydraError::Usage(format!(
                        "unsupported proxy_kind '{}'",
                        other
                    )))
                }
            };
            let net = NetworkProfile {
                proxy_kind,
                proxy_host: args
                    .get("proxy_host")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                proxy_port: args
                    .get("proxy_port")
                    .and_then(|v| v.as_u64())
                    .map(|p| p as u16),
                proxy_username: None,
                proxy_password: None,
                mitm_enabled: args
                    .get("mitm_enabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                ssl_pinning_bypass: args
                    .get("ssl_pinning_bypass")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                offline: args
                    .get("offline")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                latency_ms: args
                    .get("latency_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u32,
                bandwidth_kbps: args
                    .get("bandwidth_kbps")
                    .and_then(|v| v.as_u64())
                    .map(|b| b as u32),
            };
            controller.set_network(instance, net.clone()).await?;
            text_result(json!({ "ok": true, "network": net }))
        }
        "add_hook" => {
            let instance = req_str(args, "instance")?;
            let id = req_str(args, "id")?.to_string();
            let class_name = req_str(args, "class_name")?.to_string();
            let method_name = req_str(args, "method_name")?.to_string();
            let descriptor = args
                .get("descriptor")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let enabled = args
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let kind_str = req_str(args, "kind")?;
            let hook_kind = match kind_str {
                "trace" => HookKind::Trace,
                "return_bool" => HookKind::ReturnBool {
                    value: args
                        .get("value")
                        .and_then(|v| v.as_bool())
                        .ok_or_else(|| {
                            ZydraError::Usage("return_bool hook requires boolean 'value'".into())
                        })?,
                },
                "return_int" => HookKind::ReturnInt {
                    value: args
                        .get("value")
                        .and_then(|v| v.as_i64())
                        .ok_or_else(|| {
                            ZydraError::Usage("return_int hook requires integer 'value'".into())
                        })? as i32,
                },
                "return_null" => HookKind::ReturnNull,
                "return_string" => HookKind::ReturnString {
                    value: args
                        .get("value")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| {
                            ZydraError::Usage("return_string hook requires string 'value'".into())
                        })?
                        .to_string(),
                },
                "ssl_pinning_bypass" => HookKind::SslPinningBypass,
                other => {
                    return Err(ZydraError::Usage(format!(
                        "unsupported hook kind '{}'",
                        other
                    )))
                }
            };
            let spec = HookSpec {
                id,
                class_name,
                method_name,
                descriptor,
                hook: hook_kind,
                enabled,
            };
            controller.add_hook(instance, spec.clone()).await?;
            text_result(json!({ "ok": true, "hook": spec }))
        }
        "ram_budget" => {
            let budget = controller.ram_budget().await?;
            text_result(serde_json::to_value(budget).unwrap_or_default())
        }
        _ => return Ok(None),
    };
    Ok(Some(out))
}
