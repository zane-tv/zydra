//! 8-lane workspace architecture verification and crate integrity checker.

use crate::packaging::workspace_root;
use anyhow::{bail, Result};
use serde_json::json;
use std::path::Path;

pub struct LaneSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub crates: &'static [&'static str],
}

pub const WORKSPACE_LANES: &[LaneSpec] = &[
    LaneSpec {
        id: "Layer-0",
        name: "Frozen Contracts",
        crates: &[
            "crates/core/zydra-types",
            "crates/core/zydra-proto",
            "crates/core/zydra-abi",
        ],
    },
    LaneSpec {
        id: "Lane-A",
        name: "Package & DEX Frontend",
        crates: &["crates/dex/zydra-apk", "crates/dex/zydra-dex"],
    },
    LaneSpec {
        id: "Lane-B",
        name: "Clean-Room DEX VM, GC, Cranelift JIT & JDWP",
        crates: &[
            "crates/vm/zydra-gc",
            "crates/vm/zydra-interp",
            "crates/vm/zydra-jit",
            "crates/vm/zydra-jdwp",
        ],
    },
    LaneSpec {
        id: "Lane-C",
        name: "ARM64 ELF Loader, Bionic & Native Shims",
        crates: &[
            "crates/native/zydra-elf",
            "crates/native/zydra-bionic",
            "crates/native/zydra-shims",
        ],
    },
    LaneSpec {
        id: "Lane-D",
        name: "Android 14 (API 34) Framework",
        crates: &[
            "crates/framework/zydra-fw-core",
            "crates/framework/zydra-fw-ui",
            "crates/framework/zydra-fw-web",
            "crates/framework/zydra-fw-gms",
        ],
    },
    LaneSpec {
        id: "Lane-E",
        name: "Pure-Rust GPU Rendering & Media",
        crates: &[
            "crates/render/zydra-render-2d",
            "crates/render/zydra-render-gles",
            "crates/render/zydra-media",
        ],
    },
    LaneSpec {
        id: "Lane-F",
        name: "Security Sandbox, VFS, Net Proxy & Virtual Device",
        crates: &[
            "crates/sys/zydra-vfs",
            "crates/sys/zydra-sandbox",
            "crates/sys/zydra-net",
            "crates/sys/zydra-device",
        ],
    },
    LaneSpec {
        id: "Lane-G",
        name: "Control Plane, Daemon, ADB/JDWP, REST/WS & MCP",
        crates: &[
            "crates/control/zydra-daemon",
            "crates/control/zydra-client",
            "crates/control/zydra-adb",
            "crates/control/zydra-api",
            "crates/control/zydra-mcp",
        ],
    },
    LaneSpec {
        id: "Lane-H",
        name: "GPUI Design System & Desktop UI",
        crates: &[
            "crates/ui/zydra-theme",
            "crates/ui/zydra-ui-fleet",
            "crates/ui/zydra-ui-player",
        ],
    },
    LaneSpec {
        id: "Layer-3",
        name: "Executables & Packaging Tooling",
        crates: &[
            "apps/zydra-worker",
            "apps/zydra-daemon-bin",
            "apps/zydra-cli",
            "apps/zydra-desktop",
            "xtask",
        ],
    },
];

#[derive(Debug)]
pub struct LaneCheckSummary {
    pub total_crates: usize,
    pub verified_crates: usize,
    pub missing_crates: Vec<String>,
    pub entitlements_ok: bool,
    pub info_plist_ok: bool,
    pub cargo_lock_ok: bool,
}

impl LaneCheckSummary {
    pub fn is_healthy(&self) -> bool {
        self.missing_crates.is_empty()
            && self.entitlements_ok
            && self.info_plist_ok
            && self.cargo_lock_ok
    }
}

pub fn verify_workspace_lanes(root: &Path) -> Result<LaneCheckSummary> {
    let mut total_crates = 0usize;
    let mut verified_crates = 0usize;
    let mut missing_crates = Vec::new();

    for lane in WORKSPACE_LANES {
        for rel in lane.crates {
            total_crates += 1;
            let crate_dir = root.join(rel);
            let cargo_toml = crate_dir.join("Cargo.toml");
            let src_dir = crate_dir.join("src");
            if cargo_toml.is_file() && src_dir.is_dir() {
                verified_crates += 1;
            } else {
                missing_crates.push((*rel).to_string());
            }
        }
    }

    let entitlements_path = root.join("packaging/entitlements.plist");
    let entitlements_ok = std::fs::read_to_string(&entitlements_path)
        .map(|s| {
            s.contains("com.apple.security.custom-x18-abi-toggle")
                && s.contains("com.apple.security.cs.allow-jit")
        })
        .unwrap_or(false);

    let info_plist_path = root.join("packaging/Info.plist");
    let info_plist_ok = std::fs::read_to_string(&info_plist_path)
        .map(|s| s.contains("zydra-desktop") && s.contains("dev.zydra.desktop"))
        .unwrap_or(false);

    let cargo_lock_ok = root.join("Cargo.lock").is_file();

    Ok(LaneCheckSummary {
        total_crates,
        verified_crates,
        missing_crates,
        entitlements_ok,
        info_plist_ok,
        cargo_lock_ok,
    })
}

pub fn run_check_lanes(as_json: bool) -> Result<()> {
    let root = workspace_root()?;
    let summary = verify_workspace_lanes(&root)?;

    if as_json {
        let lanes_json: Vec<serde_json::Value> = WORKSPACE_LANES
            .iter()
            .map(|lane| {
                let statuses: Vec<serde_json::Value> = lane
                    .crates
                    .iter()
                    .map(|rel| {
                        let ok = root.join(rel).join("Cargo.toml").is_file()
                            && root.join(rel).join("src").is_dir();
                        json!({ "path": rel, "ok": ok })
                    })
                    .collect();
                json!({
                    "id": lane.id,
                    "name": lane.name,
                    "crates": statuses,
                })
            })
            .collect();

        let payload = json!({
            "workspace_root": root,
            "total_crates": summary.total_crates,
            "verified_crates": summary.verified_crates,
            "missing_crates": summary.missing_crates,
            "entitlements_ok": summary.entitlements_ok,
            "info_plist_ok": summary.info_plist_ok,
            "cargo_lock_ok": summary.cargo_lock_ok,
            "healthy": summary.is_healthy(),
            "lanes": lanes_json,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        println!("Zydra 8-Lane Architecture Verification ({})", root.display());
        println!(
            "{:<10} {:<48} {:<10} {}",
            "LANE", "SUBSYSTEM", "CRATES", "STATUS"
        );
        println!("{}", "-".repeat(78));
        for lane in WORKSPACE_LANES {
            let ok_count = lane
                .crates
                .iter()
                .filter(|rel| {
                    root.join(rel).join("Cargo.toml").is_file()
                        && root.join(rel).join("src").is_dir()
                })
                .count();
            let status = if ok_count == lane.crates.len() {
                "OK"
            } else {
                "MISSING"
            };
            println!(
                "{:<10} {:<48} {}/{:<8} {}",
                lane.id,
                lane.name,
                ok_count,
                lane.crates.len(),
                status
            );
        }
        println!("{}", "-".repeat(78));
        println!(
            "Crates verified: {}/{} | entitlements(x18+jit)={} | Info.plist={} | Cargo.lock={}",
            summary.verified_crates,
            summary.total_crates,
            if summary.entitlements_ok { "OK" } else { "FAIL" },
            if summary.info_plist_ok { "OK" } else { "FAIL" },
            if summary.cargo_lock_ok { "OK" } else { "FAIL" },
        );
    }

    if !summary.is_healthy() {
        bail!(
            "workspace integrity check failed (missing={:?}, entitlements_ok={}, info_plist_ok={}, cargo_lock_ok={})",
            summary.missing_crates,
            summary.entitlements_ok,
            summary.info_plist_ok,
            summary.cargo_lock_ok
        );
    }
    Ok(())
}
