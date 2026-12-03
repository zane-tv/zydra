//! `zydrad` — Zydra multi-instance Android 14 supervisor daemon executable.
//!
//! Runs all control-plane services concurrently on Tokio:
//! - Unix domain socket newline-delimited JSON-RPC 2.0 server (`zydra-daemon`)
//! - Embedded Axum REST + WebSocket + Streamable HTTP MCP server (`zydra-api`)
//! - Standalone ADB host server (`:5037`) + dynamic per-instance `VirtualAdbdServer` (`127.0.0.1:5555+`)
//! - Ephemeral AI agent lease reaper & clean `SIGINT`/`SIGTERM` shutdown.

mod adb_supervisor;
mod media;
mod storage;
mod worker;

use adb_supervisor::run_adbd_supervisor;
use anyhow::Result;
use clap::Parser;
use media::RealMediaHooks;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use storage::RealStorageOps;
use tokio::sync::{watch, Notify};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use worker::{discover_worker_binary, SubprocessWorkerLauncher};
use zydra_abi::InstanceController;
use zydra_adb::{run_adb_host_server, AdbBridgeState};
use zydra_daemon::{run_unix_socket_server, DaemonConfig, ZydraDaemon};
use zydra_proto::{default_home_dir, DEFAULT_ADB_SERVER_PORT, DEFAULT_API_PORT};

/// Zydra background supervisor daemon (`zydrad`).
#[derive(Debug, Parser)]
#[command(name = "zydrad", version, about = "Zydra Android 14 fleet supervisor daemon")]
struct DaemonArgs {
    /// Zydra home directory (defaults to `$ZYDRA_HOME` or `~/.zydra`).
    #[arg(long)]
    home: Option<PathBuf>,

    /// Unix domain socket path for JSON-RPC 2.0 clients (defaults to `<home>/daemon.sock`).
    #[arg(long)]
    socket: Option<PathBuf>,

    /// Bind address for embedded Axum REST + WebSocket + Streamable HTTP MCP server.
    #[arg(long, default_value_t = default_api_bind())]
    api_bind: String,

    /// Optional Bearer authentication token for HTTP/WS/MCP endpoints (also reads `ZYDRA_API_TOKEN`).
    #[arg(long)]
    api_token: Option<String>,

    /// Local TCP port for standalone ADB host server (`:5037` smart-socket mode).
    #[arg(long, default_value_t = DEFAULT_ADB_SERVER_PORT)]
    adb_port: u16,

    /// Disable the standalone ADB host server (`:5037`).
    #[arg(long, default_value_t = false)]
    no_adb: bool,

    /// Path to `zydra-worker` binary (auto-discovered beside `zydrad` if omitted).
    #[arg(long)]
    worker_bin: Option<PathBuf>,

    /// Run virtual Android workers in-process (`LocalWorkerLauncher`) instead of spawning subprocesses.
    #[arg(long, default_value_t = false)]
    in_process: bool,

    /// Enable macOS Seatbelt SBPL sandboxing + POSIX rlimits in spawned `zydra-worker` processes.
    #[arg(long, default_value_t = false)]
    sandbox: bool,

    /// Optional explicit override for global host RAM budget in MB (defaults to 70% of host RAM).
    #[arg(long)]
    ram_budget_mb: Option<u64>,
}

fn default_api_bind() -> String {
    format!("127.0.0.1:{}", DEFAULT_API_PORT)
}

impl DaemonArgs {
    fn effective_api_token(&self) -> Option<String> {
        self.api_token
            .clone()
            .filter(|t| !t.is_empty())
            .or_else(|| {
                std::env::var("ZYDRA_API_TOKEN")
                    .ok()
                    .filter(|t| !t.is_empty())
            })
    }

    fn into_daemon_config(&self) -> DaemonConfig {
        let home_dir = self.home.clone().unwrap_or_else(default_home_dir);
        let socket_path = self
            .socket
            .clone()
            .unwrap_or_else(|| home_dir.join("daemon.sock"));
        let mut cfg = DaemonConfig::with_home(home_dir);
        cfg.socket_path = socket_path;
        cfg.api_bind = self.api_bind.clone();
        cfg.adb_server_port = if self.no_adb { None } else { Some(self.adb_port) };
        cfg.ram_budget_mb = self.ram_budget_mb;
        cfg
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing();

    let args = DaemonArgs::parse();
    let api_token = args.effective_api_token();
    let cfg = args.into_daemon_config();

    let worker_bin = if args.in_process {
        None
    } else {
        discover_worker_binary(args.worker_bin.clone())
    };
    let adb_notify = Arc::new(Notify::new());

    let launcher = Arc::new(SubprocessWorkerLauncher::new(
        worker_bin.clone(),
        args.in_process,
        args.sandbox,
        Some(Arc::clone(&adb_notify)),
    ));
    let storage = Arc::new(RealStorageOps::new());
    let media = Arc::new(RealMediaHooks::new());

    let daemon = Arc::new(ZydraDaemon::with_hooks(
        cfg.clone(),
        launcher.clone(),
        storage,
        media,
    )?);

    info!(
        version = env!("CARGO_PKG_VERSION"),
        home = %cfg.home_dir.display(),
        socket = %cfg.socket_path.display(),
        api_bind = %cfg.api_bind,
        api_auth = api_token.is_some(),
        adb_host_port = ?cfg.adb_server_port,
        worker_mode = if launcher.uses_subprocess() { "subprocess" } else { "in-process" },
        worker_bin = ?launcher.worker_bin(),
        sandbox = args.sandbox,
        "starting zydrad control plane"
    );

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let adb_state = Arc::new(AdbBridgeState::new());

    // 1. Unix domain socket JSON-RPC 2.0 server.
    let rpc_daemon = Arc::clone(&daemon);
    let rpc_socket = cfg.socket_path.clone();
    let rpc_shutdown_rx = shutdown_rx.clone();
    let rpc_shutdown_tx = shutdown_tx.clone();
    let rpc_task = tokio::spawn(async move {
        let res = run_unix_socket_server(rpc_daemon, rpc_socket, rpc_shutdown_rx).await;
        // If `daemon.shutdown` RPC ended the Unix socket server, fan out shutdown globally.
        let _ = rpc_shutdown_tx.send(true);
        if let Err(err) = res {
            error!(error = %err, "Unix JSON-RPC server exited with error");
        }
    });

    // 2. Embedded Axum REST + WebSocket + Streamable HTTP MCP server.
    let api_controller: Arc<dyn InstanceController> = Arc::clone(&daemon) as _;
    let api_bind = cfg.api_bind.clone();
    let api_shutdown_rx = shutdown_rx.clone();
    let api_shutdown_tx = shutdown_tx.clone();
    let api_task = tokio::spawn(async move {
        if let Err(err) = zydra_api::serve(api_controller, Some(&api_bind), api_token, api_shutdown_rx).await {
            error!(bind = %api_bind, error = %err, "zydra-api server exited with error");
            let _ = api_shutdown_tx.send(true);
        }
    });

    // 3. Optional standalone ADB host server (`:5037` smart-socket mode).
    let adb_host_task = cfg.adb_server_port.map(|adb_port| {
        let adb_addr = SocketAddr::from((Ipv4Addr::LOCALHOST, adb_port));
        let controller: Arc<dyn InstanceController> = Arc::clone(&daemon) as _;
        let state = Arc::clone(&adb_state);
        let rx = shutdown_rx.clone();
        tokio::spawn(async move {
            if let Err(err) = run_adb_host_server(controller, state, adb_addr, rx).await {
                warn!(
                    addr = %adb_addr,
                    error = %err,
                    "standalone ADB host server stopped or unavailable (per-instance VirtualAdbdServer 5555+ remains active)"
                );
            }
        })
    });

    // 4. Dynamic per-instance `VirtualAdbdServer` supervisor (`127.0.0.1:5555+`).
    let adbd_supervisor_task = tokio::spawn(run_adbd_supervisor(
        Arc::clone(&daemon),
        Arc::clone(&adb_state),
        adb_notify,
        shutdown_rx.clone(),
    ));

    // 5. Periodic AI agent ephemeral lease reaper.
    let reaper_daemon = Arc::clone(&daemon);
    let mut reaper_shutdown_rx = shutdown_rx.clone();
    let reaper_task = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(5));
        loop {
            tokio::select! {
                _ = reaper_shutdown_rx.changed() => {
                    if *reaper_shutdown_rx.borrow() {
                        break;
                    }
                }
                _ = ticker.tick() => {
                    let reaped = reaper_daemon.reap_expired_leases().await;
                    if reaped > 0 {
                        info!(reaped, "reaped expired ephemeral leases");
                    }
                }
            }
        }
    });

    // Wait for SIGINT, SIGTERM, or internal shutdown (e.g. `daemon.shutdown` RPC).
    wait_for_shutdown_signal(shutdown_rx.clone()).await;
    info!("zydrad shutting down cleanly...");
    let _ = shutdown_tx.send(true);

    // Gracefully stop all running instances so child `zydra-worker` processes exit cleanly.
    if let Ok(instances) = daemon.list_instances().await {
        for inst in instances {
            if inst.adb_port.is_some()
                || matches!(
                    inst.status,
                    zydra_types::InstanceStatus::Running
                        | zydra_types::InstanceStatus::Headless
                        | zydra_types::InstanceStatus::Starting
                        | zydra_types::InstanceStatus::Paused
                )
            {
                let _ = daemon.stop_instance(inst.id.as_str()).await;
            }
        }
    }

    let _ = rpc_task.await;
    let _ = api_task.await;
    if let Some(task) = adb_host_task {
        let _ = task.await;
    }
    let _ = adbd_supervisor_task.await;
    let _ = reaper_task.await;

    info!("zydrad stopped");
    Ok(())
}

async fn wait_for_shutdown_signal(mut shutdown_rx: watch::Receiver<bool>) {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = signal(SignalKind::terminate()).ok();

        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                info!("received SIGINT");
            }
            _ = async {
                if let Some(ref mut s) = sigterm {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {
                info!("received SIGTERM");
            }
            _ = async {
                while !*shutdown_rx.borrow() {
                    if shutdown_rx.changed().await.is_err() {
                        break;
                    }
                }
            } => {}
        }
    }

    #[cfg(not(unix))]
    {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                info!("received SIGINT");
            }
            _ = async {
                while !*shutdown_rx.borrow() {
                    if shutdown_rx.changed().await.is_err() {
                        break;
                    }
                }
            } => {}
        }
    }
}

fn init_tracing() {
    let env_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_target(false)
        .try_init();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_daemon_cli_flags_and_builds_config() {
        let args = DaemonArgs::try_parse_from([
            "zydrad",
            "--home",
            "/tmp/zydra-test-home",
            "--socket",
            "/tmp/zydra-test.sock",
            "--api-bind",
            "127.0.0.1:7878",
            "--api-token",
            "tok-123",
            "--adb-port",
            "5039",
            "--worker-bin",
            "/usr/local/bin/zydra-worker",
            "--in-process",
            "--sandbox",
            "--ram-budget-mb",
            "8192",
        ])
        .unwrap();

        assert_eq!(args.effective_api_token().as_deref(), Some("tok-123"));
        assert!(args.in_process);
        assert!(args.sandbox);
        assert_eq!(
            args.worker_bin,
            Some(PathBuf::from("/usr/local/bin/zydra-worker"))
        );

        let cfg = args.into_daemon_config();
        assert_eq!(cfg.home_dir, PathBuf::from("/tmp/zydra-test-home"));
        assert_eq!(cfg.socket_path, PathBuf::from("/tmp/zydra-test.sock"));
        assert_eq!(cfg.api_bind, "127.0.0.1:7878");
        assert_eq!(cfg.adb_server_port, Some(5039));
        assert_eq!(cfg.ram_budget_mb, Some(8192));

        let no_adb = DaemonArgs::try_parse_from(["zydrad", "--no-adb"]).unwrap();
        assert_eq!(no_adb.into_daemon_config().adb_server_port, None);
    }
}
