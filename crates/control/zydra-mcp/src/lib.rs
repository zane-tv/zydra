//! `zydra-mcp` — Clean-room Model Context Protocol (MCP `2024-11-05` / `2025-03-26`) server
//! backed by `Arc<dyn InstanceController>`.
//!
//! Supports both:
//! - stdio transport (`McpServer::serve_stdio`) for `zydra mcp`
//! - JSON-RPC request handling (`McpServer::handle_jsonrpc`) mounted on `zydra-api` at `POST /mcp`

pub mod tools;

use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tracing::debug;
use zydra_abi::InstanceController;
use zydra_types::ZydraResult;

pub const MCP_PROTOCOL_LATEST: &str = "2025-03-26";
pub const MCP_PROTOCOL_LEGACY: &str = "2024-11-05";

/// Clean-room MCP server exposing Zydra virtual Android control-plane tools and resources.
#[derive(Clone)]
pub struct McpServer {
    controller: Arc<dyn InstanceController>,
}

impl McpServer {
    pub fn new(controller: Arc<dyn InstanceController>) -> Self {
        Self { controller }
    }

    pub fn controller(&self) -> &Arc<dyn InstanceController> {
        &self.controller
    }

    /// Run MCP over process stdin/stdout using newline-delimited JSON-RPC 2.0.
    pub async fn serve_stdio(&self) -> ZydraResult<()> {
        let stdin = tokio::io::stdin();
        let stdout = tokio::io::stdout();
        self.serve_io(stdin, stdout).await
    }

    /// Run MCP over arbitrary async reader/writer streams (used by stdio & tests).
    pub async fn serve_io<R, W>(&self, reader: R, mut writer: W) -> ZydraResult<()>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut lines = BufReader::new(reader).lines();
        while let Some(line) = lines.next_line().await? {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let response = match serde_json::from_str::<Value>(trimmed) {
                Ok(payload) => self.handle_jsonrpc(payload).await,
                Err(err) => Some(jsonrpc_error(
                    Value::Null,
                    -32700,
                    format!("parse error: {}", err),
                )),
            };
            if let Some(resp) = response {
                let mut bytes = serde_json::to_vec(&resp).unwrap_or_default();
                bytes.push(b'\n');
                writer.write_all(&bytes).await?;
                writer.flush().await?;
            }
        }
        Ok(())
    }

    /// Handle a JSON-RPC 2.0 request, notification, or batch array.
    /// Returns `None` for notifications that expect no JSON-RPC response body.
    pub async fn handle_jsonrpc(&self, payload: Value) -> Option<Value> {
        match payload {
            Value::Array(items) => {
                if items.is_empty() {
                    return Some(jsonrpc_error(
                        Value::Null,
                        -32600,
                        "empty JSON-RPC batch".into(),
                    ));
                }
                let mut responses = Vec::new();
                for item in items {
                    if let Some(resp) = self.handle_single_message(item).await {
                        responses.push(resp);
                    }
                }
                if responses.is_empty() {
                    None
                } else {
                    Some(Value::Array(responses))
                }
            }
            single => self.handle_single_message(single).await,
        }
    }

    async fn handle_single_message(&self, msg: Value) -> Option<Value> {
        let Some(obj) = msg.as_object() else {
            return Some(jsonrpc_error(
                Value::Null,
                -32600,
                "invalid JSON-RPC request object".into(),
            ));
        };

        let id = obj.get("id").cloned();
        let Some(method) = obj.get("method").and_then(|v| v.as_str()) else {
            return Some(jsonrpc_error(
                id.unwrap_or(Value::Null),
                -32600,
                "missing JSON-RPC method".into(),
            ));
        };
        let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));

        // JSON-RPC notifications omit `id` and expect no reply.
        if method.starts_with("notifications/") || id.is_none() {
            debug!(method = %method, "handled MCP notification");
            return None;
        }
        let id = id.unwrap();

        match method {
            "initialize" => {
                let requested = params
                    .get("protocolVersion")
                    .and_then(|v| v.as_str())
                    .unwrap_or(MCP_PROTOCOL_LATEST);
                let negotiated = match requested {
                    MCP_PROTOCOL_LEGACY => MCP_PROTOCOL_LEGACY,
                    _ => MCP_PROTOCOL_LATEST,
                };
                Some(jsonrpc_ok(
                    id,
                    json!({
                        "protocolVersion": negotiated,
                        "capabilities": {
                            "tools": { "listChanged": false },
                            "resources": { "subscribe": false, "listChanged": false }
                        },
                        "serverInfo": {
                            "name": "zydra-mcp",
                            "version": env!("CARGO_PKG_VERSION")
                        }
                    }),
                ))
            }
            "ping" => Some(jsonrpc_ok(id, json!({}))),
            "tools/list" => Some(jsonrpc_ok(
                id,
                json!({
                    "tools": tools::tool_definitions()
                }),
            )),
            "tools/call" => {
                let Some(tool_name) = params.get("name").and_then(|v| v.as_str()) else {
                    return Some(jsonrpc_error(
                        id,
                        -32602,
                        "tools/call requires 'name' string".into(),
                    ));
                };
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match tools::call_tool(&self.controller, tool_name, &args).await {
                    Ok(result) => Some(jsonrpc_ok(id, result)),
                    Err(unknown_msg) => Some(jsonrpc_error(id, -32602, unknown_msg)),
                }
            }
            "resources/list" => match self.list_resources().await {
                Ok(resources) => Some(jsonrpc_ok(id, json!({ "resources": resources }))),
                Err(err) => Some(jsonrpc_error(id, err.jsonrpc_code(), err.to_string())),
            },
            "resources/read" => {
                let Some(uri) = params.get("uri").and_then(|v| v.as_str()) else {
                    return Some(jsonrpc_error(
                        id,
                        -32602,
                        "resources/read requires 'uri' string".into(),
                    ));
                };
                match self.read_resource(uri).await {
                    Ok(contents) => Some(jsonrpc_ok(id, json!({ "contents": [contents] }))),
                    Err(err) => Some(jsonrpc_error(id, err.jsonrpc_code(), err.to_string())),
                }
            }
            unknown => Some(jsonrpc_error(
                id,
                -32601,
                format!("method not found: {}", unknown),
            )),
        }
    }

    async fn list_resources(&self) -> ZydraResult<Vec<Value>> {
        let mut resources = vec![
            json!({
                "uri": "zydra://status",
                "name": "Daemon Status",
                "description": "Current Zydra daemon status, ports, and RAM budget.",
                "mimeType": "application/json"
            }),
            json!({
                "uri": "zydra://ram-budget",
                "name": "RAM Budget",
                "description": "Global host RAM budget and running instance usage.",
                "mimeType": "application/json"
            }),
            json!({
                "uri": "zydra://instances",
                "name": "Instances",
                "description": "All configured virtual Android instances.",
                "mimeType": "application/json"
            }),
        ];

        if let Ok(instances) = self.controller.list_instances().await {
            for inst in instances {
                resources.push(json!({
                    "uri": format!("zydra://instances/{}/profile", inst.id),
                    "name": format!("{} profile", inst.name),
                    "mimeType": "application/json"
                }));
                resources.push(json!({
                    "uri": format!("zydra://instances/{}/ui-tree", inst.id),
                    "name": format!("{} UI tree", inst.name),
                    "mimeType": "application/xml"
                }));
                resources.push(json!({
                    "uri": format!("zydra://instances/{}/logcat", inst.id),
                    "name": format!("{} logcat", inst.name),
                    "mimeType": "text/plain"
                }));
            }
        }
        Ok(resources)
    }

    async fn read_resource(&self, uri: &str) -> ZydraResult<Value> {
        match uri {
            "zydra://status" => {
                let status = self.controller.daemon_status().await?;
                Ok(json!({
                    "uri": uri,
                    "mimeType": "application/json",
                    "text": serde_json::to_string_pretty(&status).unwrap_or_default()
                }))
            }
            "zydra://ram-budget" => {
                let budget = self.controller.ram_budget().await?;
                Ok(json!({
                    "uri": uri,
                    "mimeType": "application/json",
                    "text": serde_json::to_string_pretty(&budget).unwrap_or_default()
                }))
            }
            "zydra://instances" => {
                let list = self.controller.list_instances().await?;
                Ok(json!({
                    "uri": uri,
                    "mimeType": "application/json",
                    "text": serde_json::to_string_pretty(&list).unwrap_or_default()
                }))
            }
            _ => {
                if let Some(rest) = uri.strip_prefix("zydra://instances/") {
                    if let Some((inst_id, kind)) = rest.split_once('/') {
                        return match kind {
                            "profile" => {
                                let profile = self.controller.get_instance(inst_id).await?;
                                Ok(json!({
                                    "uri": uri,
                                    "mimeType": "application/json",
                                    "text": serde_json::to_string_pretty(&profile).unwrap_or_default()
                                }))
                            }
                            "ui-tree" => {
                                let tree = self.controller.dump_ui_tree(inst_id).await?;
                                Ok(json!({
                                    "uri": uri,
                                    "mimeType": "application/xml",
                                    "text": tree.to_uiautomator_xml()
                                }))
                            }
                            "logcat" => {
                                let logs = self.controller.logcat(inst_id, 200).await?;
                                let mut text = String::new();
                                for l in logs {
                                    text.push_str(&format!(
                                        "{} {} {}: {}\n",
                                        l.timestamp_ms,
                                        l.level.short_char(),
                                        l.tag,
                                        l.message
                                    ));
                                }
                                Ok(json!({
                                    "uri": uri,
                                    "mimeType": "text/plain",
                                    "text": text
                                }))
                            }
                            _ => Err(zydra_types::ZydraError::NotFound(format!(
                                "unknown resource '{}'",
                                uri
                            ))),
                        };
                    }
                }
                Err(zydra_types::ZydraError::NotFound(format!(
                    "resource '{}' not found",
                    uri
                )))
            }
        }
    }
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_error(id: Value, code: i32, message: String) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::path::PathBuf;
    use std::pin::Pin;
    use std::sync::Mutex;
    use zydra_proto::{
        CloneInstanceParams, CreateInstanceParams, DaemonStatus, InstallPackageParams,
        LeaseAcquireParams, ScreenCaptureResult, StartInstanceParams, SurfaceDescriptor,
    };
    use zydra_types::{
        DeviceIdentity, GpsPoint, HookSpec, HttpTrafficEntry, InputEvent, InstalledPackage,
        InstanceMetrics, InstanceProfile, InstanceStatus, LeaseInfo, LogEntry,
        NetworkProfile, RamBudgetStatus, Rect, SensorState, SnapshotInfo, UiNode, ZydraError,
    };

    type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

    struct MockController {
        instances: Mutex<Vec<InstanceProfile>>,
        taps: Mutex<Vec<(f32, f32)>>,
        leases: Mutex<Vec<LeaseInfo>>,
    }

    impl MockController {
        fn new() -> Self {
            let mut p = InstanceProfile::new("mcp-pixel", PathBuf::from("/tmp/mcp-pixel"));
            p.status = InstanceStatus::Running;
            Self {
                instances: Mutex::new(vec![p]),
                taps: Mutex::new(Vec::new()),
                leases: Mutex::new(Vec::new()),
            }
        }
    }

    impl InstanceController for MockController {
        fn daemon_status<'life0, 'async_trait>(
            &'life0 self,
        ) -> BoxFut<'async_trait, ZydraResult<DaemonStatus>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async {
                Ok(DaemonStatus {
                    version: "0.1.0".into(),
                    pid: 123,
                    uptime_secs: 10,
                    socket_path: PathBuf::from("/tmp/daemon.sock"),
                    api_bind: "127.0.0.1:7777".into(),
                    adb_server_port: Some(5037),
                    ram_budget: RamBudgetStatus {
                        host_total_mb: 16384,
                        budget_mb: 11468,
                        used_mb: 384,
                        available_mb: 11084,
                        running_instances: 1,
                        max_recommended_instances: 29,
                    },
                    total_instances: 1,
                    active_leases: 0,
                })
            })
        }

        fn ram_budget<'life0, 'async_trait>(
            &'life0 self,
        ) -> BoxFut<'async_trait, ZydraResult<RamBudgetStatus>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async {
                Ok(RamBudgetStatus {
                    host_total_mb: 16384,
                    budget_mb: 11468,
                    used_mb: 384,
                    available_mb: 11084,
                    running_instances: 1,
                    max_recommended_instances: 29,
                })
            })
        }

        fn create_instance<'life0, 'async_trait>(
            &'life0 self,
            params: CreateInstanceParams,
        ) -> BoxFut<'async_trait, ZydraResult<InstanceProfile>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            let p = InstanceProfile::new(params.name, PathBuf::from("/tmp/new"));
            self.instances.lock().unwrap().push(p.clone());
            Box::pin(async move { Ok(p) })
        }

        fn list_instances<'life0, 'async_trait>(
            &'life0 self,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<InstanceProfile>>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            let list = self.instances.lock().unwrap().clone();
            Box::pin(async move { Ok(list) })
        }

        fn get_instance<'life0, 'life1, 'async_trait>(
            &'life0 self,
            id_or_name: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<InstanceProfile>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            let found = self
                .instances
                .lock()
                .unwrap()
                .iter()
                .find(|p| p.id.as_str() == id_or_name || p.name == id_or_name)
                .cloned();
            Box::pin(async move {
                found.ok_or_else(|| ZydraError::NotFound("instance not found".into()))
            })
        }

        fn delete_instance<'life0, 'life1, 'async_trait>(
            &'life0 self,
            id_or_name: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            self.instances
                .lock()
                .unwrap()
                .retain(|p| p.id.as_str() != id_or_name && p.name != id_or_name);
            Box::pin(async { Ok(()) })
        }

        fn clone_instance<'life0, 'async_trait>(
            &'life0 self,
            params: CloneInstanceParams,
        ) -> BoxFut<'async_trait, ZydraResult<InstanceProfile>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            let p = InstanceProfile::new(params.new_name, PathBuf::from("/tmp/clone"));
            self.instances.lock().unwrap().push(p.clone());
            Box::pin(async move { Ok(p) })
        }

        fn start_instance<'life0, 'async_trait>(
            &'life0 self,
            params: StartInstanceParams,
        ) -> BoxFut<'async_trait, ZydraResult<InstanceProfile>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            let mut guard = self.instances.lock().unwrap();
            let res = guard
                .iter_mut()
                .find(|p| p.id.as_str() == params.instance || p.name == params.instance)
                .map(|p| {
                    p.status = InstanceStatus::Running;
                    p.clone()
                });
            Box::pin(async move {
                res.ok_or_else(|| ZydraError::NotFound("instance not found".into()))
            })
        }

        fn stop_instance<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn instance_metrics<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<InstanceMetrics>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(InstanceMetrics::default()) })
        }

        fn install_package<'life0, 'async_trait>(
            &'life0 self,
            _: InstallPackageParams,
        ) -> BoxFut<'async_trait, ZydraResult<InstalledPackage>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Err(ZydraError::Internal("unused".into())) })
        }

        fn uninstall_package<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: &'life2 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn list_packages<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<InstalledPackage>>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(vec![]) })
        }

        fn launch_package<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: &'life2 str,
            _: Option<String>,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn send_input<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            event: InputEvent,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            if let InputEvent::Tap { x, y } = event {
                self.taps.lock().unwrap().push((x, y));
            }
            Box::pin(async { Ok(()) })
        }

        fn capture_screen<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<ScreenCaptureResult>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async {
                Ok(ScreenCaptureResult {
                    width: 1080,
                    height: 2400,
                    png_base64: "iVBORw0KGgoAAAANSUhEUg==".into(),
                })
            })
        }

        fn surface_info<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<SurfaceDescriptor>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Err(ZydraError::Internal("unused".into())) })
        }

        fn dump_ui_tree<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<UiNode>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async {
                Ok(UiNode {
                    index: 0,
                    class_name: "android.widget.FrameLayout".into(),
                    package: "com.zydra.demo".into(),
                    resource_id: "android:id/content".into(),
                    text: "Home".into(),
                    content_desc: String::new(),
                    bounds: Rect::new(0, 0, 1080, 2400),
                    clickable: false,
                    enabled: true,
                    focused: false,
                    scrollable: false,
                    checked: false,
                    children: vec![],
                })
            })
        }

        fn create_snapshot<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: &'life2 str,
        ) -> BoxFut<'async_trait, ZydraResult<SnapshotInfo>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Err(ZydraError::Internal("unused".into())) })
        }

        fn restore_snapshot<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: &'life2 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn list_snapshots<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<SnapshotInfo>>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(vec![]) })
        }

        fn delete_snapshot<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: &'life2 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn acquire_lease<'life0, 'async_trait>(
            &'life0 self,
            params: LeaseAcquireParams,
        ) -> BoxFut<'async_trait, ZydraResult<LeaseInfo>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            let lease: LeaseInfo = serde_json::from_value(json!({
                "lease_id": "lease-test-1",
                "instance_id": "zyd-ephemeral1",
                "holder": params.holder,
                "created_at": "2026-01-01T00:00:00Z",
                "expires_at": "2026-01-01T00:05:00Z",
                "ephemeral": true
            }))
            .unwrap();
            self.leases.lock().unwrap().push(lease.clone());
            Box::pin(async move { Ok(lease) })
        }

        fn release_lease<'life0, 'life1, 'async_trait>(
            &'life0 self,
            lease_id: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            self.leases.lock().unwrap().retain(|l| l.lease_id != lease_id);
            Box::pin(async { Ok(()) })
        }

        fn list_leases<'life0, 'async_trait>(
            &'life0 self,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<LeaseInfo>>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            let list = self.leases.lock().unwrap().clone();
            Box::pin(async move { Ok(list) })
        }

        fn set_identity<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: DeviceIdentity,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn set_gps<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: GpsPoint,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn set_sensors<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: SensorState,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn set_network<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: NetworkProfile,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn logcat<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: usize,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<LogEntry>>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(vec![]) })
        }

        fn http_traffic<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: usize,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<HttpTrafficEntry>>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(vec![]) })
        }

        fn add_hook<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: HookSpec,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn remove_hook<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: &'life2 str,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }

        fn list_hooks<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<HookSpec>>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(vec![]) })
        }

        fn set_privileged<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _: &'life1 str,
            _: bool,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn mcp_initialize_tools_list_and_tool_calls() {
        let mock = Arc::new(MockController::new());
        let server = McpServer::new(mock.clone());

        // 1. initialize (2024-11-05 & 2025-03-26)
        let init = server
            .handle_jsonrpc(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }
            }))
            .await
            .unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(init["result"]["serverInfo"]["name"], "zydra-mcp");

        // Notification yields None
        assert!(server
            .handle_jsonrpc(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await
            .is_none());

        // 2. tools/list completeness
        let list_resp = server
            .handle_jsonrpc(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }))
            .await
            .unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 22);
        let expected_names = [
            "instance_list",
            "instance_create",
            "instance_start",
            "instance_stop",
            "instance_clone",
            "instance_delete",
            "instance_lease",
            "instance_release_lease",
            "package_install",
            "package_launch",
            "screen_capture",
            "ui_tree",
            "input_tap",
            "input_swipe",
            "input_type",
            "input_key",
            "logcat",
            "http_traffic",
            "set_gps",
            "set_network",
            "add_hook",
            "ram_budget",
        ];
        for name in expected_names {
            let entry = tools.iter().find(|t| t["name"] == name).unwrap();
            assert_eq!(entry["inputSchema"]["type"], "object");
            assert!(entry["description"].as_str().unwrap().len() > 5);
        }

        // 3. Lifecycle: instance_create -> instance_start -> instance_delete
        let created = server
            .handle_jsonrpc(json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "instance_create", "arguments": { "name": "agent-phone" } }
            }))
            .await
            .unwrap();
        assert_eq!(created["result"]["isError"], false);

        // 4. screen_capture returns MCP image content block
        let cap = server
            .handle_jsonrpc(json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": { "name": "screen_capture", "arguments": { "instance": "mcp-pixel" } }
            }))
            .await
            .unwrap();
        let blocks = cap["result"]["content"].as_array().unwrap();
        assert_eq!(blocks[0]["type"], "image");
        assert_eq!(blocks[0]["mimeType"], "image/png");
        assert_eq!(blocks[0]["data"], "iVBORw0KGgoAAAANSUhEUg==");

        // 5. ui_tree (xml)
        let ui = server
            .handle_jsonrpc(json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": { "name": "ui_tree", "arguments": { "instance": "mcp-pixel", "format": "xml" } }
            }))
            .await
            .unwrap();
        assert!(ui["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("<hierarchy"));

        // 6. input_tap
        let tap = server
            .handle_jsonrpc(json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": { "name": "input_tap", "arguments": { "instance": "mcp-pixel", "x": 320, "y": 640 } }
            }))
            .await
            .unwrap();
        assert_eq!(tap["result"]["isError"], false);
        assert_eq!(*mock.taps.lock().unwrap(), vec![(320.0, 640.0)]);

        // 7. Lease acquire & release
        let lease = server
            .handle_jsonrpc(json!({
                "jsonrpc": "2.0",
                "id": 7,
                "method": "tools/call",
                "params": { "name": "instance_lease", "arguments": { "holder": "claude-agent", "ttl_seconds": 90 } }
            }))
            .await
            .unwrap();
        assert_eq!(lease["result"]["isError"], false);
        assert_eq!(mock.leases.lock().unwrap().len(), 1);

        let rel = server
            .handle_jsonrpc(json!({
                "jsonrpc": "2.0",
                "id": 8,
                "method": "tools/call",
                "params": { "name": "instance_release_lease", "arguments": { "lease_id": "lease-test-1" } }
            }))
            .await
            .unwrap();
        assert_eq!(rel["result"]["isError"], false);
        assert!(mock.leases.lock().unwrap().is_empty());

        // 8. resources/list & resources/read
        let res_list = server
            .handle_jsonrpc(json!({ "jsonrpc": "2.0", "id": 9, "method": "resources/list" }))
            .await
            .unwrap();
        assert!(!res_list["result"]["resources"].as_array().unwrap().is_empty());

        let res_read = server
            .handle_jsonrpc(json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "resources/read",
                "params": { "uri": "zydra://ram-budget" }
            }))
            .await
            .unwrap();
        assert!(res_read["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("16384"));
    }

    #[tokio::test]
    async fn mcp_stdio_transport_ping_hooks_gps_and_errors() {
        let mock = Arc::new(MockController::new());
        let server = McpServer::new(mock);

        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#, "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#, "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"add_hook","arguments":{"instance":"mcp-pixel","id":"h1","class_name":"com.Foo","method_name":"bar","kind":"return_bool","value":true}}}"#, "\n",
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"set_gps","arguments":{"instance":"mcp-pixel","latitude":37.7,"longitude":-122.4}}}"#, "\n",
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"nonexistent_tool","arguments":{}}}"#, "\n"
        );
        let mut out = Vec::new();
        server.serve_io(input.as_bytes(), &mut out).await.unwrap();

        let text = String::from_utf8(out).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        // Notification produced no output line, so 5 responses total
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0]["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(lines[1]["result"], json!({}));
        assert_eq!(lines[2]["result"]["isError"], false);
        assert_eq!(lines[3]["result"]["isError"], false);
        assert_eq!(lines[4]["error"]["code"], -32602);
    }
}
