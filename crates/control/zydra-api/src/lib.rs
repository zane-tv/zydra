//! `zydra-api` — Embedded Axum 0.8 REST API + WebSocket + Streamable HTTP MCP Server.

mod ws;

use axum::body::Body;
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tower_http::cors::CorsLayer;
use tracing::info;
use zydra_abi::InstanceController;
use zydra_mcp::McpServer;
use zydra_proto::{
    CloneInstanceParams, CreateInstanceParams, InstallPackageParams, LeaseAcquireParams,
    StartInstanceParams, DEFAULT_API_PORT,
};
use zydra_types::{
    DeviceIdentity, GpsPoint, HookSpec, InputEvent, LaunchMode, NetworkProfile, SensorState,
    ZydraError, ZydraResult,
};

/// Shared application state for Axum handlers.
#[derive(Clone)]
pub struct AppState {
    pub controller: Arc<dyn InstanceController>,
    pub mcp: Arc<McpServer>,
    pub auth_token: Option<Arc<String>>,
}

/// Structured API error wrapper converting `ZydraError` into HTTP responses.
#[derive(Debug)]
pub struct ApiError(pub ZydraError);

impl From<ZydraError> for ApiError {
    fn from(value: ZydraError) -> Self {
        Self(value)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match &self.0 {
            ZydraError::Usage(_) | ZydraError::Protocol(_) | ZydraError::Format(_) => {
                StatusCode::BAD_REQUEST
            }
            ZydraError::NotFound(_) => StatusCode::NOT_FOUND,
            ZydraError::Busy(_) => StatusCode::CONFLICT,
            ZydraError::ResourceExhausted(_) => StatusCode::TOO_MANY_REQUESTS,
            ZydraError::BootTimeout(_) => StatusCode::GATEWAY_TIMEOUT,
            ZydraError::Sandbox(_) => StatusCode::FORBIDDEN,
            ZydraError::Network(_) => StatusCode::BAD_GATEWAY,
            ZydraError::Runtime(_) | ZydraError::Io(_) | ZydraError::Internal(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        let body = json!({
            "error": {
                "code": self.0.error_code(),
                "message": self.0.to_string(),
                "exit_code": self.0.exit_code()
            }
        });
        (status, Json(body)).into_response()
    }
}

type ApiResult<T> = Result<T, ApiError>;

/// Build the complete Axum 0.8 router with REST endpoints, WebSocket `/v1/ws`,
/// Streamable HTTP MCP `POST /mcp`, and optional Bearer Token authentication.
pub fn build_router(
    controller: Arc<dyn InstanceController>,
    auth_token: Option<String>,
) -> Router {
    let mcp = Arc::new(McpServer::new(Arc::clone(&controller)));
    let state = AppState {
        controller,
        mcp,
        auth_token: auth_token.filter(|t| !t.is_empty()).map(Arc::new),
    };

    let protected = Router::new()
        // Daemon status & budget
        .route("/v1/status", get(get_status))
        .route("/v1/ram-budget", get(get_ram_budget))
        // Instances CRUD & lifecycle
        .route("/v1/instances", get(list_instances).post(create_instance))
        .route(
            "/v1/instances/{id}",
            get(get_instance).delete(delete_instance),
        )
        .route("/v1/instances/{id}/start", post(start_instance))
        .route("/v1/instances/{id}/stop", post(stop_instance))
        .route("/v1/instances/{id}/clone", post(clone_instance))
        .route("/v1/instances/{id}/metrics", get(get_metrics))
        // Packages
        .route(
            "/v1/instances/{id}/packages",
            get(list_packages).post(install_package),
        )
        .route(
            "/v1/instances/{id}/packages/launch",
            post(launch_package),
        )
        .route(
            "/v1/instances/{id}/packages/{package}",
            delete(uninstall_package),
        )
        // Input, Screen & UI Tree
        .route("/v1/instances/{id}/input", post(send_input))
        .route("/v1/instances/{id}/screenshot", get(get_screenshot))
        .route("/v1/instances/{id}/surface", get(get_surface))
        .route("/v1/instances/{id}/ui-tree", get(get_ui_tree))
        // Snapshots
        .route(
            "/v1/instances/{id}/snapshots",
            get(list_snapshots).post(create_snapshot),
        )
        .route(
            "/v1/instances/{id}/snapshots/{snapshot_id}",
            delete(delete_snapshot),
        )
        .route(
            "/v1/instances/{id}/snapshots/{snapshot_id}/restore",
            post(restore_snapshot),
        )
        // Debugging, Logs, HTTP Traffic & Hooks
        .route("/v1/instances/{id}/logcat", get(get_logcat))
        .route("/v1/instances/{id}/http-traffic", get(get_http_traffic))
        .route("/v1/instances/{id}/hooks", get(list_hooks).post(add_hook))
        .route(
            "/v1/instances/{id}/hooks/{hook_id}",
            delete(remove_hook),
        )
        // Virtual device properties & sensors
        .route(
            "/v1/instances/{id}/identity",
            put(set_identity).post(set_identity),
        )
        .route("/v1/instances/{id}/gps", put(set_gps).post(set_gps))
        .route(
            "/v1/instances/{id}/sensors",
            put(set_sensors).post(set_sensors),
        )
        .route(
            "/v1/instances/{id}/network",
            put(set_network).post(set_network),
        )
        .route(
            "/v1/instances/{id}/privileged",
            put(set_privileged).post(set_privileged),
        )
        // Ephemeral AI agent leases
        .route("/v1/leases", get(list_leases).post(acquire_lease))
        .route("/v1/leases/{lease_id}", delete(release_lease))
        // WebSocket live stream
        .route("/v1/ws", get(ws::ws_handler))
        // Streamable HTTP MCP endpoint
        .route("/mcp", post(mcp_post))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            bearer_auth_middleware,
        ));

    Router::new()
        .route("/health", get(health))
        .merge(protected)
        .layer(CorsLayer::permissive())
        .with_state(state)
}

/// Bind and serve the Zydra API server (defaults to `127.0.0.1:7777`).
pub async fn serve(
    controller: Arc<dyn InstanceController>,
    bind_addr: Option<&str>,
    auth_token: Option<String>,
    shutdown_rx: watch::Receiver<bool>,
) -> ZydraResult<()> {
    let default_bind = format!("127.0.0.1:{}", DEFAULT_API_PORT);
    let addr = bind_addr.unwrap_or(&default_bind);
    let listener = TcpListener::bind(addr).await?;
    serve_with_listener(controller, listener, auth_token, shutdown_rx).await
}

/// Serve the Zydra API router over an existing `TcpListener`.
pub async fn serve_with_listener(
    controller: Arc<dyn InstanceController>,
    listener: TcpListener,
    auth_token: Option<String>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> ZydraResult<()> {
    let addr = listener.local_addr()?;
    info!(addr = %addr, "zydra-api REST/WS/MCP server listening");
    let app = build_router(controller, auth_token);
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            while !*shutdown_rx.borrow() {
                if shutdown_rx.changed().await.is_err() {
                    break;
                }
            }
        })
        .await
        .map_err(ZydraError::Io)
}

async fn bearer_auth_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if let Some(expected) = &state.auth_token {
        let provided = req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "));

        let valid = match provided {
            Some(tok) => constant_time_eq(tok.as_bytes(), expected.as_bytes()),
            None => false,
        };

        if !valid {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "error": {
                        "code": "unauthorized",
                        "message": "missing or invalid Bearer token"
                    }
                })),
            )
                .into_response();
        }
    }
    next.run(req).await
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

// --- Route Handlers ---

async fn health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "zydra-api",
        "version": env!("CARGO_PKG_VERSION")
    }))
}

async fn get_status(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let status = state.controller.daemon_status().await?;
    Ok(Json(serde_json::to_value(status).unwrap_or_default()))
}

async fn get_ram_budget(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let budget = state.controller.ram_budget().await?;
    Ok(Json(serde_json::to_value(budget).unwrap_or_default()))
}

async fn list_instances(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let list = state.controller.list_instances().await?;
    Ok(Json(serde_json::to_value(list).unwrap_or_default()))
}

async fn create_instance(
    State(state): State<AppState>,
    Json(params): Json<CreateInstanceParams>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let created = state.controller.create_instance(params).await?;
    Ok((
        StatusCode::CREATED,
        Json(serde_json::to_value(created).unwrap_or_default()),
    ))
}

async fn get_instance(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let profile = state.controller.get_instance(&id).await?;
    Ok(Json(serde_json::to_value(profile).unwrap_or_default()))
}

async fn delete_instance(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    state.controller.delete_instance(&id).await?;
    Ok(Json(json!({ "deleted": true, "id": id })))
}

#[derive(Deserialize, Default)]
struct StartBody {
    #[serde(default)]
    launch_mode: LaunchMode,
    #[serde(default)]
    force: bool,
}

async fn start_instance(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<StartBody>>,
) -> ApiResult<Json<Value>> {
    let body = body.map(|b| b.0).unwrap_or_default();
    let profile = state
        .controller
        .start_instance(StartInstanceParams {
            instance: id,
            launch_mode: body.launch_mode,
            force: body.force,
        })
        .await?;
    Ok(Json(serde_json::to_value(profile).unwrap_or_default()))
}

async fn stop_instance(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    state.controller.stop_instance(&id).await?;
    Ok(Json(json!({ "stopped": true, "id": id })))
}

#[derive(Deserialize)]
struct CloneBody {
    new_name: String,
}

async fn clone_instance(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<CloneBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let cloned = state
        .controller
        .clone_instance(CloneInstanceParams {
            source: id,
            new_name: body.new_name,
        })
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(serde_json::to_value(cloned).unwrap_or_default()),
    ))
}

async fn get_metrics(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let metrics = state.controller.instance_metrics(&id).await?;
    Ok(Json(serde_json::to_value(metrics).unwrap_or_default()))
}

async fn list_packages(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let pkgs = state.controller.list_packages(&id).await?;
    Ok(Json(serde_json::to_value(pkgs).unwrap_or_default()))
}

#[derive(Deserialize)]
struct InstallPackageBody {
    apk_path: PathBuf,
    #[serde(default)]
    grant_permissions: bool,
}

async fn install_package(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<InstallPackageBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let pkg = state
        .controller
        .install_package(InstallPackageParams {
            instance: id,
            apk_path: body.apk_path,
            grant_permissions: body.grant_permissions,
        })
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(serde_json::to_value(pkg).unwrap_or_default()),
    ))
}

async fn uninstall_package(
    State(state): State<AppState>,
    Path((id, package)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    state.controller.uninstall_package(&id, &package).await?;
    Ok(Json(json!({ "uninstalled": true, "package": package })))
}

#[derive(Deserialize)]
struct LaunchPackageBody {
    package: String,
    #[serde(default)]
    activity: Option<String>,
}

async fn launch_package(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<LaunchPackageBody>,
) -> ApiResult<Json<Value>> {
    state
        .controller
        .launch_package(&id, &body.package, body.activity)
        .await?;
    Ok(Json(json!({ "launched": true, "package": body.package })))
}

async fn send_input(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(event): Json<InputEvent>,
) -> ApiResult<Json<Value>> {
    state.controller.send_input(&id, event).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Default)]
struct FormatQuery {
    format: Option<String>,
}

async fn get_screenshot(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<FormatQuery>,
) -> ApiResult<Response> {
    let cap = state.controller.capture_screen(&id).await?;
    if query.format.as_deref() == Some("png") {
        let bytes = decode_base64_standard(&cap.png_base64)
            .map_err(|msg| ApiError(ZydraError::Internal(msg)))?;
        let resp = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/png")
            .body(Body::from(bytes))
            .map_err(|err| ApiError(ZydraError::Internal(err.to_string())))?;
        Ok(resp)
    } else {
        Ok(Json(serde_json::to_value(cap).unwrap_or_default()).into_response())
    }
}

async fn get_surface(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let desc = state.controller.surface_info(&id).await?;
    Ok(Json(serde_json::to_value(desc).unwrap_or_default()))
}

async fn get_ui_tree(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<FormatQuery>,
) -> ApiResult<Response> {
    let tree = state.controller.dump_ui_tree(&id).await?;
    if query.format.as_deref() == Some("xml") {
        let xml = tree.to_uiautomator_xml();
        let resp = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/xml; charset=utf-8")
            .body(Body::from(xml))
            .map_err(|err| ApiError(ZydraError::Internal(err.to_string())))?;
        Ok(resp)
    } else {
        Ok(Json(serde_json::to_value(tree).unwrap_or_default()).into_response())
    }
}

async fn list_snapshots(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let snaps = state.controller.list_snapshots(&id).await?;
    Ok(Json(serde_json::to_value(snaps).unwrap_or_default()))
}

#[derive(Deserialize)]
struct CreateSnapshotBody {
    name: String,
}

async fn create_snapshot(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<CreateSnapshotBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let snap = state.controller.create_snapshot(&id, &body.name).await?;
    Ok((
        StatusCode::CREATED,
        Json(serde_json::to_value(snap).unwrap_or_default()),
    ))
}

async fn restore_snapshot(
    State(state): State<AppState>,
    Path((id, snapshot_id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    state.controller.restore_snapshot(&id, &snapshot_id).await?;
    Ok(Json(json!({ "restored": true, "snapshot_id": snapshot_id })))
}

async fn delete_snapshot(
    State(state): State<AppState>,
    Path((id, snapshot_id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    state.controller.delete_snapshot(&id, &snapshot_id).await?;
    Ok(Json(json!({ "deleted": true, "snapshot_id": snapshot_id })))
}

#[derive(Deserialize)]
struct LimitQuery {
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    200
}

async fn get_logcat(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<LimitQuery>,
) -> ApiResult<Json<Value>> {
    let entries = state.controller.logcat(&id, q.limit).await?;
    Ok(Json(serde_json::to_value(entries).unwrap_or_default()))
}

async fn get_http_traffic(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<LimitQuery>,
) -> ApiResult<Json<Value>> {
    let entries = state.controller.http_traffic(&id, q.limit).await?;
    Ok(Json(serde_json::to_value(entries).unwrap_or_default()))
}

async fn list_hooks(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let hooks = state.controller.list_hooks(&id).await?;
    Ok(Json(serde_json::to_value(hooks).unwrap_or_default()))
}

async fn add_hook(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(hook): Json<HookSpec>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    state.controller.add_hook(&id, hook).await?;
    Ok((StatusCode::CREATED, Json(json!({ "ok": true }))))
}

async fn remove_hook(
    State(state): State<AppState>,
    Path((id, hook_id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    state.controller.remove_hook(&id, &hook_id).await?;
    Ok(Json(json!({ "deleted": true, "hook_id": hook_id })))
}

async fn set_identity(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(identity): Json<DeviceIdentity>,
) -> ApiResult<Json<Value>> {
    state.controller.set_identity(&id, identity).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn set_gps(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(gps): Json<GpsPoint>,
) -> ApiResult<Json<Value>> {
    state.controller.set_gps(&id, gps).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn set_sensors(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(sensors): Json<SensorState>,
) -> ApiResult<Json<Value>> {
    state.controller.set_sensors(&id, sensors).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn set_network(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(network): Json<NetworkProfile>,
) -> ApiResult<Json<Value>> {
    state.controller.set_network(&id, network).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct PrivilegedBody {
    enabled: bool,
}

async fn set_privileged(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PrivilegedBody>,
) -> ApiResult<Json<Value>> {
    state.controller.set_privileged(&id, body.enabled).await?;
    Ok(Json(json!({ "ok": true, "enabled": body.enabled })))
}

async fn list_leases(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let leases = state.controller.list_leases().await?;
    Ok(Json(serde_json::to_value(leases).unwrap_or_default()))
}

async fn acquire_lease(
    State(state): State<AppState>,
    Json(params): Json<LeaseAcquireParams>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let lease = state.controller.acquire_lease(params).await?;
    Ok((
        StatusCode::CREATED,
        Json(serde_json::to_value(lease).unwrap_or_default()),
    ))
}

async fn release_lease(
    State(state): State<AppState>,
    Path(lease_id): Path<String>,
) -> ApiResult<Json<Value>> {
    state.controller.release_lease(&lease_id).await?;
    Ok(Json(json!({ "released": true, "lease_id": lease_id })))
}

/// Streamable HTTP MCP handler (`POST /mcp`).
async fn mcp_post(State(state): State<AppState>, Json(payload): Json<Value>) -> Response {
    match state.mcp.handle_jsonrpc(payload).await {
        Some(resp) => (StatusCode::OK, Json(resp)).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

/// Minimal standard RFC 4648 base64 decoder used for `?format=png` screenshot responses.
fn decode_base64_standard(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity((input.len() * 3) / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;

    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return Err(format!("invalid base64 byte 0x{:02x}", b)),
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::http::Request;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Mutex;
    use tower::ServiceExt;
    use zydra_proto::{DaemonStatus, ScreenCaptureResult, SurfaceDescriptor};
    use zydra_types::{
        HttpTrafficEntry, InstalledPackage, InstanceMetrics, InstanceProfile, InstanceStatus,
        LeaseInfo, LogEntry, RamBudgetStatus, Rect, SnapshotInfo, UiNode,
    };

    type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

    struct MockController {
        instances: Mutex<Vec<InstanceProfile>>,
    }

    impl MockController {
        fn new() -> Self {
            Self {
                instances: Mutex::new(Vec::new()),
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
            let count = self.instances.lock().unwrap().len();
            Box::pin(async move {
                Ok(DaemonStatus {
                    version: "0.1.0".into(),
                    pid: 999,
                    uptime_secs: 42,
                    socket_path: PathBuf::from("/tmp/zydra.sock"),
                    api_bind: "127.0.0.1:7777".into(),
                    adb_server_port: Some(5037),
                    ram_budget: RamBudgetStatus {
                        host_total_mb: 16384,
                        budget_mb: 11468,
                        used_mb: 0,
                        available_mb: 11468,
                        running_instances: 0,
                        max_recommended_instances: 29,
                    },
                    total_instances: count,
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
                    used_mb: 0,
                    available_mb: 11468,
                    running_instances: 0,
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
            let p = InstanceProfile::new(params.name, PathBuf::from("/tmp/api-inst"));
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
            let mut guard = self.instances.lock().unwrap();
            let before = guard.len();
            guard.retain(|p| p.id.as_str() != id_or_name && p.name != id_or_name);
            let existed = guard.len() < before;
            Box::pin(async move {
                if existed {
                    Ok(())
                } else {
                    Err(ZydraError::NotFound("instance not found".into()))
                }
            })
        }

        fn clone_instance<'life0, 'async_trait>(
            &'life0 self,
            params: CloneInstanceParams,
        ) -> BoxFut<'async_trait, ZydraResult<InstanceProfile>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            let p = InstanceProfile::new(params.new_name, PathBuf::from("/tmp/api-clone"));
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
            let found = guard
                .iter_mut()
                .find(|p| p.id.as_str() == params.instance || p.name == params.instance)
                .map(|p| {
                    p.status = InstanceStatus::Running;
                    p.clone()
                });
            Box::pin(async move {
                found.ok_or_else(|| ZydraError::NotFound("instance not found".into()))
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
            _: InputEvent,
        ) -> BoxFut<'async_trait, ZydraResult<()>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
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
                    // Base64 of "\x89PNG\r\n\x1a\n"
                    png_base64: "iVBORw0KGgo=".into(),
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
                    package: "com.zydra.app".into(),
                    resource_id: "android:id/content".into(),
                    text: String::new(),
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
            _: LeaseAcquireParams,
        ) -> BoxFut<'async_trait, ZydraResult<LeaseInfo>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Err(ZydraError::Internal("unused".into())) })
        }

        fn release_lease<'life0, 'life1, 'async_trait>(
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

        fn list_leases<'life0, 'async_trait>(
            &'life0 self,
        ) -> BoxFut<'async_trait, ZydraResult<Vec<LeaseInfo>>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Ok(vec![]) })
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
    async fn rest_crud_screenshot_and_mcp_streamable_http() {
        let controller: Arc<dyn InstanceController> = Arc::new(MockController::new());
        let app = build_router(controller, None);

        // 1. Health check
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        // 2. POST /v1/instances
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/instances")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"name":"api-pixel"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
        let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let created: InstanceProfile = serde_json::from_slice(&body).unwrap();
        assert_eq!(created.name, "api-pixel");

        // 3. GET /v1/instances/{id}/screenshot (JSON and ?format=png)
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/v1/instances/{}/screenshot", created.id))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let cap: ScreenCaptureResult = serde_json::from_slice(&body).unwrap();
        assert_eq!(cap.width, 1080);

        let png_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/v1/instances/{}/screenshot?format=png", created.id))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(png_resp.status(), StatusCode::OK);
        let png_bytes = to_bytes(png_resp.into_body(), usize::MAX).await.unwrap();
        assert_eq!(&png_bytes[..8], b"\x89PNG\r\n\x1a\n");

        // 4. POST /mcp tools/list
        let mcp_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/mcp")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(mcp_resp.status(), StatusCode::OK);
        let mcp_body = to_bytes(mcp_resp.into_body(), usize::MAX).await.unwrap();
        let mcp_json: Value = serde_json::from_slice(&mcp_body).unwrap();
        assert_eq!(mcp_json["result"]["tools"].as_array().unwrap().len(), 22);

        // 5. DELETE /v1/instances/{id}
        let del_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri(format!("/v1/instances/{}", created.id))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(del_resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn bearer_token_auth_enforces_401_and_allows_200() {
        let controller: Arc<dyn InstanceController> = Arc::new(MockController::new());
        let app = build_router(controller, Some("top-secret-token".into()));

        // Without Authorization header -> 401
        let unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // With wrong Bearer token -> 401
        let wrong = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/status")
                    .header(header::AUTHORIZATION, "Bearer wrong-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

        // With valid Bearer token -> 200
        let ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/status")
                    .header(header::AUTHORIZATION, "Bearer top-secret-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ok.status(), StatusCode::OK);

        // POST /mcp also enforces Bearer token
        let mcp_unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/mcp")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(mcp_unauth.status(), StatusCode::UNAUTHORIZED);

        let mcp_auth = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/mcp")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, "Bearer top-secret-token")
                    .body(Body::from(
                        r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(mcp_auth.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn additional_rest_endpoints_and_mcp_notification_202() {
        let controller: Arc<dyn InstanceController> = Arc::new(MockController::new());
        let app = build_router(controller, None);

        // Create instance
        let create = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/instances")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"name":"extra-phone"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(create.status(), StatusCode::CREATED);
        let inst: InstanceProfile =
            serde_json::from_slice(&to_bytes(create.into_body(), usize::MAX).await.unwrap())
                .unwrap();

        // UI tree XML
        let ui = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/v1/instances/{}/ui-tree?format=xml", inst.id))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ui.status(), StatusCode::OK);
        let xml = String::from_utf8(to_bytes(ui.into_body(), usize::MAX).await.unwrap().to_vec())
            .unwrap();
        assert!(xml.contains("<hierarchy"));

        // GPS update
        let gps_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(format!("/v1/instances/{}/gps", inst.id))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_string(&GpsPoint::default()).unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(gps_resp.status(), StatusCode::OK);

        // 404 mapping for missing instance
        let missing = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/instances/nonexistent")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        // MCP notification returns 202 Accepted
        let notif = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/mcp")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(notif.status(), StatusCode::ACCEPTED);
    }
}
