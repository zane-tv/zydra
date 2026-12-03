//! macOS Seatbelt SBPL sandboxing, `rlimit` guardrails, and fleet RAM budget tracking.

mod ram_budget;
mod seatbelt;

pub use ram_budget::{
    current_process_max_rss_bytes, host_total_ram_mb, process_rss_bytes, RamBudgetTracker,
    FLEET_RAM_BUDGET_DENOMINATOR, FLEET_RAM_BUDGET_NUMERATOR,
};
pub use seatbelt::MacOsSandbox;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use zydra_abi::SandboxEnforcer;
    use zydra_types::{InstanceId, ResourceLimits, ZydraError};

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "zydra-sandbox-test-{}-{}-{n}",
                std::process::id(),
                tag
            ));
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn sbpl_profile_validates_with_sandbox_exec_and_blocks_sensitive_and_sibling_paths() {
        let tmp = TempDirGuard::new("sbpl");
        let instances_root = tmp.path().join("instances");
        let my_rootfs = instances_root.join("inst-a/rootfs");
        let sibling_rootfs = instances_root.join("inst-b/rootfs");
        fs::create_dir_all(&my_rootfs).expect("create my rootfs");
        fs::create_dir_all(&sibling_rootfs).expect("create sibling rootfs");

        let allowed_file = my_rootfs.join("hello.txt");
        let sibling_secret = sibling_rootfs.join("secret.txt");
        fs::write(&allowed_file, b"allowed-instance-data").expect("write allowed file");
        fs::write(&sibling_secret, b"sibling-secret-data").expect("write sibling secret");

        let sandbox = MacOsSandbox::new().with_instances_root(instances_root.clone());

        // Inspect generated SBPL rules for both network-disabled and network-enabled modes.
        let sbpl_offline = sandbox.generate_sbpl_profile(&my_rootfs, false);
        assert!(sbpl_offline.contains("(deny default)"));
        assert!(sbpl_offline.contains("(deny network*)"));
        assert!(sbpl_offline.contains("IOSurfaceRootUserClient"));
        assert!(sbpl_offline.contains("com.apple.MTLCompilerService"));

        let sbpl_online = sandbox.generate_sbpl_profile(&my_rootfs, true);
        assert!(sbpl_online.contains("(allow network-outbound)"));
        assert!(!sbpl_online.contains("(deny network*)"));

        #[cfg(target_os = "macos")]
        {
            // 1. Both offline and online profiles pass real `/usr/bin/sandbox-exec -p <sbpl> /usr/bin/true`.
            sandbox
                .validate_profile_syntax(&my_rootfs, false)
                .expect("offline SBPL must pass sandbox-exec /usr/bin/true");
            sandbox
                .validate_profile_syntax(&my_rootfs, true)
                .expect("online SBPL must pass sandbox-exec /usr/bin/true");

            // 2. Reading and writing inside this instance's own rootfs are ALLOWED.
            let own_read = sandbox
                .run_sandboxed_command(
                    &my_rootfs,
                    false,
                    "/bin/cat",
                    &[allowed_file.to_str().expect("utf8 path")],
                )
                .expect("run sandboxed cat on own rootfs");
            assert!(
                own_read.status.success(),
                "reading own rootfs failed: {}",
                String::from_utf8_lossy(&own_read.stderr)
            );
            assert_eq!(own_read.stdout, b"allowed-instance-data");

            let own_write_path = my_rootfs.join("written-inside.txt");
            let own_write_cmd = format!(
                "printf ok > '{}'",
                own_write_path.to_str().expect("utf8 path")
            );
            let own_write = sandbox
                .run_sandboxed_command(&my_rootfs, false, "/bin/sh", &["-c", &own_write_cmd])
                .expect("run sandboxed write inside rootfs");
            assert!(
                own_write.status.success(),
                "writing inside own rootfs failed: {}",
                String::from_utf8_lossy(&own_write.stderr)
            );
            assert_eq!(fs::read(&own_write_path).expect("read written"), b"ok");

            // 2b. Writing outside rootfs (even into host temp dir) is DENIED.
            let escape_path = tmp.path().join("escaped.txt");
            let escape_cmd = format!("printf bad > '{}'", escape_path.to_str().expect("utf8 path"));
            let escape_write = sandbox
                .run_sandboxed_command(&my_rootfs, false, "/bin/sh", &["-c", &escape_cmd])
                .expect("run sandboxed write outside rootfs");
            assert!(
                !escape_write.status.success(),
                "writing outside rootfs MUST be denied by Seatbelt"
            );
            assert!(!escape_path.exists());

            // 3. Reading or listing a sibling instance under `instances_root` is DENIED.
            let sib_ls = sandbox
                .run_sandboxed_command(
                    &my_rootfs,
                    false,
                    "/bin/ls",
                    &[sibling_rootfs.to_str().expect("utf8 path")],
                )
                .expect("run sandboxed ls on sibling rootfs");
            assert!(
                !sib_ls.status.success(),
                "listing sibling instance MUST be denied by Seatbelt"
            );

            // 4. Listing `$HOME/.ssh` (when present) is strictly DENIED.
            if let Some(home) = std::env::var_os("HOME") {
                let ssh_dir = PathBuf::from(home).join(".ssh");
                if ssh_dir.exists() {
                    let ssh_ls = sandbox
                        .run_sandboxed_command(
                            &my_rootfs,
                            false,
                            "/bin/ls",
                            &[ssh_dir.to_str().expect("utf8 path")],
                        )
                        .expect("run sandboxed ls on ~/.ssh");
                    assert!(
                        !ssh_ls.status.success(),
                        "listing ~/.ssh MUST be denied by Seatbelt"
                    );
                }
            }
        }
    }

    #[test]
    fn rlimit_enforcement_validates_inputs_and_applies_safely() {
        let sandbox = MacOsSandbox::new();

        let bad_fds = ResourceLimits {
            max_open_fds: 0,
            ..ResourceLimits::default()
        };
        assert!(matches!(
            sandbox.enforce_rlimits(&bad_fds),
            Err(ZydraError::Usage(_))
        ));

        let bad_ram = ResourceLimits {
            max_ram_mb: 0,
            ..ResourceLimits::default()
        };
        assert!(matches!(
            sandbox.enforce_rlimits(&bad_ram),
            Err(ZydraError::Usage(_))
        ));

        // Apply realistic worker limits and verify the kernel updated `RLIMIT_NOFILE`.
        let safe_limits = ResourceLimits {
            max_ram_mb: 384,
            gc_heap_mb: 192,
            max_open_fds: 2048,
            cpu_quota_pct: None,
        };
        sandbox
            .enforce_rlimits(&safe_limits)
            .expect("enforce_rlimits with valid values should succeed");

        #[cfg(unix)]
        {
            let mut after = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut after) }, 0);
            assert!(after.rlim_cur <= 2048);
        }
    }

    #[test]
    fn ram_budget_tracker_16gb_mac_supports_20_plus_instances_and_enforces_cap() {
        // Simulate a 16 GB Mac (16,384 MiB) -> 75% fleet budget = 12,288 MiB (~12 GB).
        let tracker = RamBudgetTracker::with_host_ram_mb(16_384);
        let initial = tracker.status();
        assert_eq!(initial.host_total_mb, 16_384);
        assert_eq!(initial.budget_mb, 12_288);
        assert_eq!(initial.used_mb, 0);
        assert_eq!(initial.available_mb, 12_288);
        assert!(
            initial.max_recommended_instances >= 20,
            "16 GB Mac must accommodate 20+ lightweight instances (got {})",
            initial.max_recommended_instances
        );

        // Launch 20 lightweight instances at 500 MiB each -> 10,000 MiB <= 12,288 MiB.
        for i in 0..20 {
            let id = InstanceId::from(format!("zyd-inst-{i:02}"));
            let status = tracker
                .register_instance(id, None, 500, false)
                .expect("20 instances must fit comfortably within 16 GB Mac budget");
            assert_eq!(status.running_instances, i + 1);
        }
        let after_20 = tracker.status();
        assert_eq!(after_20.used_mb, 10_000);
        assert_eq!(after_20.available_mb, 2_288);

        // Launching 4 more at 500 MiB hits 12,000 MiB (still within 12,288 MiB).
        for i in 20..24 {
            tracker
                .register_instance(InstanceId::from(format!("zyd-inst-{i:02}")), None, 500, false)
                .expect("instances 21..24 fit in 12,288 MiB");
        }

        // 25th instance pushes projected RAM to 12,500 MiB > 12,288 MiB -> BLOCKED!
        let err = tracker
            .register_instance(InstanceId::from("zyd-inst-24"), None, 500, false)
            .expect_err("exceeding 75% budget must fail when force == false");
        assert!(matches!(err, ZydraError::ResourceExhausted(_)));

        // Setting `force == true` explicitly overrides the budget guardrail.
        let forced = tracker
            .register_instance(InstanceId::from("zyd-inst-24"), None, 500, true)
            .expect("force=true must bypass budget cap");
        assert_eq!(forced.running_instances, 25);
        assert_eq!(forced.used_mb, 12_500);
        assert_eq!(forced.available_mb, 0);

        // Unregistering frees budget immediately.
        tracker.unregister_instance(&InstanceId::from("zyd-inst-24"));
        assert_eq!(tracker.status().running_instances, 24);
        assert_eq!(tracker.status().used_mb, 12_000);
    }

    #[test]
    fn host_ram_and_current_process_rss_introspection_work() {
        let host_mb = host_total_ram_mb();
        assert!(host_mb >= 1024, "expected real host RAM >= 1 GB, got {host_mb} MiB");

        let pid = std::process::id();
        let rss = process_rss_bytes(pid).expect("process_rss_bytes for self");
        assert!(rss > 0, "expected non-zero RSS for current process");

        let max_rss = current_process_max_rss_bytes().expect("getrusage max rss");
        assert!(max_rss > 0, "expected non-zero max RSS via getrusage");
    }
}
