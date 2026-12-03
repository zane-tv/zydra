//! Real end-to-end multi-instance fleet benchmark harness (`cargo xtask bench-fleet`).
//!
//! Exercises:
//! - Real DEX 035 generation + bytecode verification via `zydra-dex`
//! - Real binary APK construction & strict `arm64-v8a` inspection via `zydra-apk`
//! - Real macOS APFS Copy-on-Write `clonefile(2)` instance cloning via `zydra-vfs`
//! - Real host RAM detection & process RSS telemetry via `zydra-sandbox`
//! - Multi-instance headless boot, PNG screenshot verification, UI tree dumps,
//!   and hard budget assertions (`< 2000ms` cold boot, `< 500 MB` RAM per instance).

use anyhow::{bail, Context, Result};
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use zydra_abi::{InstanceController, VirtualFs};
use zydra_apk::{build_minimal_test_apk, ApkBundle};
use zydra_daemon::{
    ApkMetadata, DaemonConfig, InMemoryMediaHooks, LocalWorkerLauncher, StorageOps, ZydraDaemon,
};
use zydra_dex::{
    verify_method, AccessFlags, ClassBuilder, DexBuilder, DexFile, Instruction, MethodBuilder,
};
use zydra_proto::{
    CloneInstanceParams, CreateInstanceParams, InstallPackageParams, StartInstanceParams,
};
use zydra_sandbox::{host_total_ram_mb, process_rss_bytes};
use zydra_types::{
    LaunchMode, RamBudgetStatus, ZydraError, ZydraResult, TARGET_MAX_COLD_BOOT_MS,
    TARGET_MAX_RAM_PER_SIMPLE_INSTANCE_MB,
};
use zydra_vfs::{clone_tree_cow, dir_logical_size_bytes, JailedVirtualFs};

const BENCH_PACKAGE: &str = "com.zydra.bench";
const BENCH_LABEL: &str = "Zydra Fleet Bench";
const BENCH_ACTIVITY: &str = ".BenchActivity";
const BENCH_FQ_ACTIVITY: &str = "com.zydra.bench.BenchActivity";

/// Production-style `StorageOps` backed by `zydra-vfs`, `zydra-apk`, and `zydra-sandbox`.
struct BenchStorageOps {
    used_apfs_cow: AtomicBool,
}

impl BenchStorageOps {
    fn new() -> Self {
        Self {
            used_apfs_cow: AtomicBool::new(false),
        }
    }

    fn apfs_cow_observed(&self) -> bool {
        self.used_apfs_cow.load(Ordering::Relaxed)
    }
}

impl StorageOps for BenchStorageOps {
    fn clone_dir(&self, src: &Path, dst: &Path) -> ZydraResult<bool> {
        let cow = clone_tree_cow(src, dst)?;
        if cow {
            self.used_apfs_cow.store(true, Ordering::Relaxed);
        }
        Ok(cow)
    }

    fn inspect_apk(&self, apk_path: &Path) -> ZydraResult<ApkMetadata> {
        if !apk_path.exists() {
            return Err(ZydraError::NotFound(format!(
                "apk '{}' not found",
                apk_path.display()
            )));
        }
        let bundle = ApkBundle::load_arm64(apk_path)?;
        Ok(ApkMetadata {
            package_name: bundle.manifest.package.clone(),
            label: bundle.app_label(),
            version_name: bundle.manifest.version_name.clone(),
            version_code: bundle.manifest.version_code,
            main_activity: bundle.manifest.main_activity.clone(),
            split_apks: bundle.split_apks.clone(),
            has_native_arm64: bundle.has_native_arm64(),
            size_bytes: bundle.size_bytes,
        })
    }

    fn host_total_ram_mb(&self) -> u64 {
        host_total_ram_mb()
    }

    fn dir_size_bytes(&self, path: &Path) -> u64 {
        dir_logical_size_bytes(path).unwrap_or(0)
    }
}

/// Complete telemetry report produced by [`run_fleet_benchmark`].
#[derive(Debug, Clone)]
pub struct FleetBenchReport {
    pub instances: usize,
    pub apk_bytes: usize,
    pub dex_bytes: usize,
    pub apfs_cow_used: bool,
    pub total_clone_ms: f64,
    pub avg_clone_ms: f64,
    pub max_clone_ms: f64,
    pub total_boot_ms: f64,
    pub avg_boot_ms: f64,
    pub max_boot_ms: f64,
    pub max_instance_rss_mb: f64,
    pub avg_instance_rss_mb: f64,
    pub host_process_rss_mb: f64,
    pub screenshots_valid: usize,
    pub ui_trees_valid: usize,
    pub ram_budget: RamBudgetStatus,
    pub boot_budget_ms: u64,
    pub rss_budget_mb: u32,
    pub all_budgets_passed: bool,
}

impl FleetBenchReport {
    pub fn to_json_value(&self) -> serde_json::Value {
        json!({
            "instances": self.instances,
            "apk_bytes": self.apk_bytes,
            "dex_bytes": self.dex_bytes,
            "apfs_cow_used": self.apfs_cow_used,
            "clone_ms": {
                "total": round2(self.total_clone_ms),
                "avg": round2(self.avg_clone_ms),
                "max": round2(self.max_clone_ms),
            },
            "boot_ms": {
                "total": round2(self.total_boot_ms),
                "avg": round2(self.avg_boot_ms),
                "max": round2(self.max_boot_ms),
                "budget": self.boot_budget_ms,
            },
            "memory_mb": {
                "avg_instance_rss": round2(self.avg_instance_rss_mb),
                "max_instance_rss": round2(self.max_instance_rss_mb),
                "instance_rss_budget": self.rss_budget_mb,
                "host_process_rss": round2(self.host_process_rss_mb),
                "ram_budget": self.ram_budget,
            },
            "verification": {
                "screenshots_valid": self.screenshots_valid,
                "ui_trees_valid": self.ui_trees_valid,
            },
            "all_budgets_passed": self.all_budgets_passed,
        })
    }

    pub fn print_table(&self) {
        println!("Zydra Fleet Benchmark Report ({} instances)", self.instances);
        println!("{}", "=".repeat(68));
        println!(
            "{:<30} {:<22} {}",
            "METRIC", "MEASURED", "BUDGET / STATUS"
        );
        println!("{}", "-".repeat(68));
        println!(
            "{:<30} {:<22} {}",
            "Synthetic APK / DEX",
            format!("{} B / {} B", self.apk_bytes, self.dex_bytes),
            "verified DEX + AXML"
        );
        println!(
            "{:<30} {:<22} {}",
            "APFS CoW clonefile(2)",
            if self.apfs_cow_used { "enabled" } else { "copy-fallback" },
            if cfg!(target_os = "macos") && self.apfs_cow_used {
                "PASS"
            } else {
                "OK"
            }
        );
        println!(
            "{:<30} {:<22} {}",
            "Clone latency (avg / max)",
            format!("{:.2} ms / {:.2} ms", self.avg_clone_ms, self.max_clone_ms),
            format!("total {:.2} ms", self.total_clone_ms)
        );
        println!(
            "{:<30} {:<22} {}",
            "Cold boot (avg / max)",
            format!("{:.2} ms / {:.2} ms", self.avg_boot_ms, self.max_boot_ms),
            format!(
                "< {} ms [{}]",
                self.boot_budget_ms,
                if self.max_boot_ms < self.boot_budget_ms as f64 {
                    "PASS"
                } else {
                    "FAIL"
                }
            )
        );
        println!(
            "{:<30} {:<22} {}",
            "Instance RSS (avg / max)",
            format!(
                "{:.1} MB / {:.1} MB",
                self.avg_instance_rss_mb, self.max_instance_rss_mb
            ),
            format!(
                "< {} MB [{}]",
                self.rss_budget_mb,
                if self.max_instance_rss_mb < self.rss_budget_mb as f64 {
                    "PASS"
                } else {
                    "FAIL"
                }
            )
        );
        println!(
            "{:<30} {:<22} {}",
            "Host bench process RSS",
            format!("{:.1} MB", self.host_process_rss_mb),
            format!("host {} MB", self.ram_budget.host_total_mb)
        );
        println!(
            "{:<30} {:<22} {}",
            "Fleet RAM budget",
            format!(
                "{} / {} MB",
                self.ram_budget.used_mb, self.ram_budget.budget_mb
            ),
            format!("{} running", self.ram_budget.running_instances)
        );
        println!(
            "{:<30} {:<22} {}",
            "PNG screenshots valid",
            format!("{}/{}", self.screenshots_valid, self.instances),
            if self.screenshots_valid == self.instances {
                "PASS"
            } else {
                "FAIL"
            }
        );
        println!(
            "{:<30} {:<22} {}",
            "UI hierarchy XML valid",
            format!("{}/{}", self.ui_trees_valid, self.instances),
            if self.ui_trees_valid == self.instances {
                "PASS"
            } else {
                "FAIL"
            }
        );
        println!("{}", "=".repeat(68));
        println!(
            "OVERALL RESULT: {}",
            if self.all_budgets_passed {
                "ALL TECHNICAL BUDGETS PASSED"
            } else {
                "BUDGET CHECK FAILED"
            }
        );
    }
}

/// Build a real verified DEX 035 payload and wrap it in a binary Android APK.
pub fn build_real_bench_apk() -> Result<(Vec<u8>, Vec<u8>)> {
    let mut builder = DexBuilder::new();
    let obj_init_idx = builder.add_method("Ljava/lang/Object;", "<init>", "V", &[]) as u16;

    let ctor = MethodBuilder::new("<init>", "V", &[])
        .access_flags(AccessFlags::PUBLIC | AccessFlags::CONSTRUCTOR)
        .instructions(
            2,
            1,
            1,
            &[
                Instruction::InvokeDirect {
                    method_idx: obj_init_idx,
                    regs: vec![1],
                },
                Instruction::ReturnVoid,
            ],
        )
        .map_err(|e| anyhow::anyhow!("encode bench ctor DEX: {}", e))?;

    // Static computeScore(int a, int b) -> int: returns (a + b) * 2
    let compute = MethodBuilder::new("computeScore", "I", &["I", "I"])
        .access_flags(AccessFlags::PUBLIC | AccessFlags::STATIC)
        .instructions(
            4,
            2,
            0,
            &[
                Instruction::AddInt {
                    dst: 0,
                    lhs: 2,
                    rhs: 3,
                },
                Instruction::Const4 { dst: 1, value: 2 },
                Instruction::MulInt {
                    dst: 0,
                    lhs: 0,
                    rhs: 1,
                },
                Instruction::Return { reg: 0 },
            ],
        )
        .map_err(|e| anyhow::anyhow!("encode bench computeScore DEX: {}", e))?;

    builder.add_class(
        ClassBuilder::new("Lcom/zydra/bench/BenchActivity;")
            .source_file("BenchActivity.java")
            .direct_method(ctor)
            .direct_method(compute),
    );

    let dex_bytes = builder.build();
    let parsed_dex =
        DexFile::parse(&dex_bytes).map_err(|e| anyhow::anyhow!("parse generated DEX: {}", e))?;
    let method = parsed_dex
        .find_method("Lcom/zydra/bench/BenchActivity;", "computeScore", "(II)I")
        .context("generated DEX missing computeScore")?;
    let code = method.code.as_ref().context("computeScore missing code")?;
    verify_method(&parsed_dex, code)
        .map_err(|e| anyhow::anyhow!("verify generated DEX bytecode: {}", e))?;

    let apk_bytes = build_minimal_test_apk(
        BENCH_PACKAGE,
        BENCH_LABEL,
        BENCH_ACTIVITY,
        Some(&dex_bytes),
    )
    .map_err(|e| anyhow::anyhow!("build minimal test APK: {}", e))?;

    Ok((dex_bytes, apk_bytes))
}

/// Run the full multi-instance fleet benchmark and assert all hard technical budgets.
pub async fn run_fleet_benchmark(instances: usize) -> Result<FleetBenchReport> {
    if instances == 0 {
        bail!("--instances must be at least 1");
    }

    let tmp = tempfile::tempdir().context("create temporary Zydra benchmark home")?;
    let (dex_bytes, apk_bytes) = build_real_bench_apk()?;
    let apk_path = tmp.path().join("zydra-bench.apk");
    std::fs::write(&apk_path, &apk_bytes)?;

    let storage = Arc::new(BenchStorageOps::new());
    let mut cfg = DaemonConfig::with_home(tmp.path());
    cfg.adb_server_port = None;

    let daemon = ZydraDaemon::with_hooks(
        cfg,
        Arc::new(LocalWorkerLauncher::new()),
        storage.clone(),
        Arc::new(InMemoryMediaHooks::new()),
    )
    .map_err(|e| anyhow::anyhow!("init benchmark daemon: {}", e))?;

    // 1. Create base instance and initialize jailed Android 14 rootfs with a 1 MiB data blob.
    let base = daemon
        .create_instance(CreateInstanceParams {
            name: "bench-base".to_string(),
            identity: None,
            network: None,
            limits: None,
        })
        .await
        .map_err(|e| anyhow::anyhow!("create base instance: {}", e))?;

    let installed = daemon
        .install_package(InstallPackageParams {
            instance: base.id.to_string(),
            apk_path,
            grant_permissions: true,
        })
        .await
        .map_err(|e| anyhow::anyhow!("install bench APK: {}", e))?;

    if installed.package_name != BENCH_PACKAGE
        || installed.label != BENCH_LABEL
        || installed.main_activity.as_deref() != Some(BENCH_FQ_ACTIVITY)
    {
        bail!(
            "APK metadata mismatch: got pkg={}, label={}, activity={:?}",
            installed.package_name,
            installed.label,
            installed.main_activity
        );
    }

    // Seed a realistic 1 MiB app state file via JailedVirtualFs to exercise real APFS CoW.
    let base_vfs = JailedVirtualFs::from_profile(&base)
        .map_err(|e| anyhow::anyhow!("init JailedVirtualFs for base: {}", e))?;
    let payload = vec![0x5Au8; 1024 * 1024];
    base_vfs
        .write_file("/data/data/com.zydra.bench/files/assets_cache.bin", &payload)
        .map_err(|e| anyhow::anyhow!("seed base rootfs payload: {}", e))?;

    // 2. APFS CoW-clone N instances from bench-base.
    let mut cloned_ids = Vec::with_capacity(instances);
    let mut clone_times_ms = Vec::with_capacity(instances);
    for i in 0..instances {
        let t0 = Instant::now();
        let cloned = daemon
            .clone_instance(CloneInstanceParams {
                source: base.id.to_string(),
                new_name: format!("bench-{:02}", i + 1),
            })
            .await
            .map_err(|e| anyhow::anyhow!("clone instance #{}: {}", i + 1, e))?;
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        clone_times_ms.push(elapsed_ms);
        cloned_ids.push(cloned.id);
    }

    // 3. Boot all N cloned instances in headless mode and measure cold boot ms.
    let initial_budget = daemon
        .ram_budget()
        .await
        .map_err(|e| anyhow::anyhow!("query initial RAM budget: {}", e))?;
    let needs_force = instances > initial_budget.max_recommended_instances;

    let mut boot_times_ms = Vec::with_capacity(instances);
    for id in &cloned_ids {
        let t0 = Instant::now();
        daemon
            .start_instance(StartInstanceParams {
                instance: id.to_string(),
                launch_mode: LaunchMode::Headless {
                    package: Some(BENCH_PACKAGE.to_string()),
                },
                force: needs_force,
            })
            .await
            .map_err(|e| anyhow::anyhow!("boot headless instance {}: {}", id, e))?;
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        boot_times_ms.push(elapsed_ms);
    }

    // 4. Verify PNG screenshots, UI hierarchy trees, and per-instance metrics across all N instances.
    let mut screenshots_valid = 0usize;
    let mut ui_trees_valid = 0usize;
    let mut instance_rss_values = Vec::with_capacity(instances);

    for id in &cloned_ids {
        let cap = daemon
            .capture_screen(id.as_str())
            .await
            .map_err(|e| anyhow::anyhow!("capture_screen {}: {}", id, e))?;
        let png = decode_base64_standard(&cap.png_base64)
            .map_err(|e| anyhow::anyhow!("decode PNG base64 for {}: {}", id, e))?;
        if png.len() >= 24 && &png[..8] == b"\x89PNG\r\n\x1a\n" && &png[12..16] == b"IHDR" {
            screenshots_valid += 1;
        }

        let tree = daemon
            .dump_ui_tree(id.as_str())
            .await
            .map_err(|e| anyhow::anyhow!("dump_ui_tree {}: {}", id, e))?;
        let xml = tree.to_uiautomator_xml();
        if tree.package == BENCH_PACKAGE && xml.contains("<hierarchy") && xml.contains(BENCH_PACKAGE)
        {
            ui_trees_valid += 1;
        }

        let metrics = daemon
            .instance_metrics(id.as_str())
            .await
            .map_err(|e| anyhow::anyhow!("instance_metrics {}: {}", id, e))?;
        instance_rss_values.push(metrics.rss_mb);
    }

    let ram_budget = daemon
        .ram_budget()
        .await
        .map_err(|e| anyhow::anyhow!("query fleet RAM budget: {}", e))?;

    let host_process_rss_mb = process_rss_bytes(std::process::id())
        .map(|b| (b as f64) / (1024.0 * 1024.0))
        .unwrap_or(0.0);

    // 5. Cleanly stop all benchmark instances.
    for id in &cloned_ids {
        daemon
            .stop_instance(id.as_str())
            .await
            .map_err(|e| anyhow::anyhow!("stop instance {}: {}", id, e))?;
    }

    let total_clone_ms: f64 = clone_times_ms.iter().sum();
    let avg_clone_ms = total_clone_ms / (instances as f64);
    let max_clone_ms = clone_times_ms
        .iter()
        .copied()
        .fold(0.0f64, f64::max);

    let total_boot_ms: f64 = boot_times_ms.iter().sum();
    let avg_boot_ms = total_boot_ms / (instances as f64);
    let max_boot_ms = boot_times_ms.iter().copied().fold(0.0f64, f64::max);

    let avg_instance_rss_mb =
        instance_rss_values.iter().sum::<f64>() / (instances as f64);
    let max_instance_rss_mb = instance_rss_values
        .iter()
        .copied()
        .fold(0.0f64, f64::max);

    let boot_ok = max_boot_ms < (TARGET_MAX_COLD_BOOT_MS as f64);
    let rss_ok = max_instance_rss_mb < (TARGET_MAX_RAM_PER_SIMPLE_INSTANCE_MB as f64);
    let screens_ok = screenshots_valid == instances;
    let ui_ok = ui_trees_valid == instances;
    let budget_ok = if needs_force {
        ram_budget.running_instances == instances
    } else {
        ram_budget.running_instances == instances && ram_budget.used_mb <= ram_budget.budget_mb
    };
    let all_budgets_passed = boot_ok && rss_ok && screens_ok && ui_ok && budget_ok;

    let report = FleetBenchReport {
        instances,
        apk_bytes: apk_bytes.len(),
        dex_bytes: dex_bytes.len(),
        apfs_cow_used: storage.apfs_cow_observed(),
        total_clone_ms,
        avg_clone_ms,
        max_clone_ms,
        total_boot_ms,
        avg_boot_ms,
        max_boot_ms,
        max_instance_rss_mb,
        avg_instance_rss_mb,
        host_process_rss_mb,
        screenshots_valid,
        ui_trees_valid,
        ram_budget,
        boot_budget_ms: TARGET_MAX_COLD_BOOT_MS,
        rss_budget_mb: TARGET_MAX_RAM_PER_SIMPLE_INSTANCE_MB,
        all_budgets_passed,
    };

    Ok(report)
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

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
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}
