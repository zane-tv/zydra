//! Sandboxed per-instance Android 14 runtime worker binary (`zydra-worker`).
//!
//! Reads newline-delimited JSON [`zydra_proto::WorkerCommand`] lines from stdin and writes
//! newline-delimited JSON [`zydra_proto::WorkerEvent`] lines to stdout. All diagnostics are
//! routed strictly to stderr.

use clap::Parser;
use std::sync::Arc;
use tokio::io::BufReader;
use tracing::{error, info};
use zydra_proto::WorkerEvent;
use zydra_vfs::JailedVirtualFs;
use zydra_worker::{
    apply_process_sandbox, load_profile_with_overrides, run_ndjson_loop, WorkerArgs, WorkerRuntime,
    WorkerRuntimeConfig,
};

#[tokio::main]
async fn main() {
    init_stderr_tracing();

    if let Err(err) = run_worker().await {
        error!(error = %err, "zydra-worker fatal error");
        let evt = WorkerEvent::Error {
            message: err.to_string(),
        };
        if let Ok(json) = serde_json::to_string(&evt) {
            println!("{json}");
        }
        std::process::exit(1);
    }
}

async fn run_worker() -> anyhow::Result<()> {
    let args = WorkerArgs::parse();
    let profile = load_profile_with_overrides(&args)?;

    // Provision jailed rootfs directory structure BEFORE entering macOS Seatbelt so sibling
    // metadata dirs exist and canonical rootfs path is known — zero APK/DEX/ELF loaded yet.
    let vfs = Arc::new(JailedVirtualFs::open(
        profile.id.clone(),
        profile.rootfs_dir.clone(),
        profile.identity.clone(),
    )?);

    let effective_jdwp_port = args.jdwp_port.or(profile.jdwp_port);

    // Enforce POSIX rlimits and macOS Seatbelt SBPL sandbox BEFORE loading any APK/DEX/ELF.
    if args.sandbox {
        let allow_network = !profile.network.offline || effective_jdwp_port.is_some();
        apply_process_sandbox(&args.rootfs, &profile.limits, allow_network)?;
    }

    let config = WorkerRuntimeConfig {
        profile,
        headless: args.headless,
        jdwp_port: effective_jdwp_port,
        use_in_memory_clipboard: args.headless,
        prefer_gpu: false,
    };

    let mut runtime = WorkerRuntime::with_vfs(config, vfs)?;

    if let Some(port) = effective_jdwp_port {
        runtime.bind_jdwp(port).await?;
    }

    info!(
        instance = %runtime.profile().id,
        headless = args.headless,
        sandbox = args.sandbox,
        jdwp_port = ?runtime.jdwp_port(),
        "zydra-worker initialized; entering NDJSON command loop"
    );

    let stdin = BufReader::new(tokio::io::stdin());
    let stdout = tokio::io::stdout();
    run_ndjson_loop(&mut runtime, stdin, stdout).await?;
    Ok(())
}

fn init_stderr_tracing() {
    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init();
}
