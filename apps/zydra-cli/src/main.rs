//! `zydra` — Unified CLI and stdio MCP bridge for the Zydra Android 14 fleet daemon (`zydrad`).

mod cli;
mod commands;
mod presets;

use clap::Parser;
use cli::{Cli, Command};
use serde_json::json;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let is_json = cli.json;
    let is_mcp = matches!(cli.command, Command::Mcp);

    // Always log to stderr (never stdout) so `--json` and `zydra mcp` stdio framing stay pristine.
    let default_filter = if is_mcp { "warn" } else { "error" };
    let env_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_filter));
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(env_filter)
        .with_target(false)
        .try_init();

    if let Err(err) = commands::run(cli).await {
        let code = err.exit_code();
        if is_json {
            let payload = json!({
                "error": {
                    "code": err.error_code(),
                    "message": err.to_string(),
                    "exit_code": code,
                }
            });
            eprintln!(
                "{}",
                serde_json::to_string_pretty(&payload).unwrap_or_else(|_| err.to_string())
            );
        } else {
            eprintln!("error [{}]: {}", err.error_code(), err);
        }
        std::process::exit(code);
    }
}
