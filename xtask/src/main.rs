//! `xtask` — Zydra build, macOS `.app`/`.dmg` packaging, 8-lane integrity checker,
//! and multi-instance fleet benchmark harness.

mod bench;
mod lanes;
mod packaging;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "xtask", about = "Zydra workspace packaging, verification, and fleet benchmark tasks")]
struct XtaskCli {
    #[command(subcommand)]
    command: XtaskCommand,
}

#[derive(Debug, Subcommand)]
enum XtaskCommand {
    /// Build binaries, assemble `target/dist/Zydra.app`, and ad-hoc codesign with entitlements.
    BundleApp {
        /// Build release binaries instead of debug binaries.
        #[arg(long)]
        release: bool,
    },

    /// Run `bundle-app` and package `target/dist/Zydra-0.1.0-arm64.dmg` via `hdiutil`.
    BundleDmg {
        /// Build release binaries instead of debug binaries.
        #[arg(long)]
        release: bool,
    },

    /// Print the 8-lane architecture summary and verify workspace crate integrity.
    CheckLanes {
        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },

    /// Run the end-to-end APFS CoW multi-instance fleet benchmark and assert all budgets.
    BenchFleet {
        /// Number of cloned headless instances to boot and verify concurrently.
        #[arg(long, default_value_t = 15)]
        instances: usize,

        /// Emit machine-readable JSON benchmark report.
        #[arg(long)]
        json: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = XtaskCli::parse();
    match cli.command {
        XtaskCommand::BundleApp { release } => {
            packaging::bundle_app(release)?;
        }
        XtaskCommand::BundleDmg { release } => {
            packaging::bundle_dmg(release)?;
        }
        XtaskCommand::CheckLanes { json } => {
            lanes::run_check_lanes(json)?;
        }
        XtaskCommand::BenchFleet { instances, json } => {
            let report = bench::run_fleet_benchmark(instances).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report.to_json_value())?);
            } else {
                report.print_table();
            }
            if !report.all_budgets_passed {
                bail!("fleet benchmark failed one or more technical budgets");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_xtask_subcommands() {
        assert!(matches!(
            XtaskCli::try_parse_from(["xtask", "bundle-app", "--release"]).unwrap().command,
            XtaskCommand::BundleApp { release: true }
        ));
        assert!(matches!(
            XtaskCli::try_parse_from(["xtask", "bundle-dmg"]).unwrap().command,
            XtaskCommand::BundleDmg { release: false }
        ));
        assert!(matches!(
            XtaskCli::try_parse_from(["xtask", "check-lanes", "--json"]).unwrap().command,
            XtaskCommand::CheckLanes { json: true }
        ));
        assert!(matches!(
            XtaskCli::try_parse_from(["xtask", "bench-fleet", "--instances", "12"]).unwrap().command,
            XtaskCommand::BenchFleet {
                instances: 12,
                json: false
            }
        ));
    }

    #[test]
    fn check_lanes_verifies_workspace_integrity() {
        let root = packaging::workspace_root().expect("workspace root");
        let summary = lanes::verify_workspace_lanes(&root).expect("verify lanes");
        assert!(summary.is_healthy(), "unhealthy workspace: {:?}", summary);
        assert!(summary.total_crates >= 35);
        assert_eq!(summary.verified_crates, summary.total_crates);
        assert!(summary.entitlements_ok);
        assert!(summary.info_plist_ok);
        assert!(summary.cargo_lock_ok);
    }

    #[tokio::test]
    async fn mini_bench_fleet_5_instances_passes_all_budgets() {
        let report = bench::run_fleet_benchmark(5)
            .await
            .expect("mini bench-fleet must succeed");
        assert_eq!(report.instances, 5);
        assert!(report.all_budgets_passed, "report failed budgets: {:?}", report);
        assert!(report.max_boot_ms < 2000.0);
        assert!(report.max_instance_rss_mb < 500.0);
        assert_eq!(report.screenshots_valid, 5);
        assert_eq!(report.ui_trees_valid, 5);
        #[cfg(target_os = "macos")]
        assert!(
            report.apfs_cow_used,
            "expected APFS CoW clonefile(2) on macOS local volume"
        );
    }
}
