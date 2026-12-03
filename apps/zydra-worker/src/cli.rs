//! CLI argument parsing, profile loading, and pre-load macOS sandbox enforcement for `zydra-worker`.

use clap::Parser;
use std::path::{Path, PathBuf};
use zydra_abi::SandboxEnforcer;
use zydra_sandbox::MacOsSandbox;
use zydra_types::{InstanceId, InstanceProfile, ResourceLimits, ZydraError, ZydraResult};

/// Command-line flags for the sandboxed per-instance Android 14 worker process.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "zydra-worker",
    version,
    about = "Sandboxed per-instance Android 14 runtime worker for Zydra"
)]
pub struct WorkerArgs {
    /// Unique identifier for this virtual Android instance.
    #[arg(long)]
    pub instance_id: String,

    /// Path to the persisted `profile.json` file for this instance.
    #[arg(long)]
    pub profile: PathBuf,

    /// Path to this instance's jailed Android rootfs directory.
    #[arg(long)]
    pub rootfs: PathBuf,

    /// Boot in ultra-low-RAM headless mode (lazy software rasterization on capture; zero VRAM).
    #[arg(long, default_value_t = false)]
    pub headless: bool,

    /// Apply macOS Seatbelt SBPL sandbox and POSIX rlimits before loading any APK/DEX/ELF.
    #[arg(long, default_value_t = false)]
    pub sandbox: bool,

    /// Optional local TCP port (`127.0.0.1:<port>`) for JDWP debugger attachment (`0` picks an ephemeral port).
    #[arg(long)]
    pub jdwp_port: Option<u16>,
}

/// Read `profile.json` and reconcile explicit CLI overrides (`--instance-id`, `--rootfs`, `--jdwp-port`).
pub fn load_profile_with_overrides(args: &WorkerArgs) -> ZydraResult<InstanceProfile> {
    let raw = std::fs::read(&args.profile).map_err(|err| {
        ZydraError::NotFound(format!(
            "failed to read instance profile '{}': {err}",
            args.profile.display()
        ))
    })?;

    let mut profile: InstanceProfile = serde_json::from_slice(&raw).map_err(|err| {
        ZydraError::Format(format!(
            "failed to parse instance profile '{}': {err}",
            args.profile.display()
        ))
    })?;

    profile.id = InstanceId::from(args.instance_id.as_str());
    profile.rootfs_dir = args.rootfs.clone();
    if args.jdwp_port.is_some() {
        profile.jdwp_port = args.jdwp_port;
    }

    Ok(profile)
}

/// Apply POSIX `rlimit` caps and macOS Seatbelt SBPL sandboxing to the current process.
///
/// MUST be invoked BEFORE loading any untrusted APK, DEX, or ARM64 ELF binary.
pub fn apply_process_sandbox(
    rootfs_dir: &Path,
    limits: &ResourceLimits,
    allow_network: bool,
) -> ZydraResult<()> {
    let mut sandbox = MacOsSandbox::new();
    if let Some(instances_root) = infer_instances_root(rootfs_dir) {
        sandbox = sandbox.with_instances_root(instances_root);
    }

    sandbox.enforce_rlimits(limits)?;
    sandbox.apply_current_process(rootfs_dir, allow_network)?;
    Ok(())
}

fn infer_instances_root(rootfs_dir: &Path) -> Option<PathBuf> {
    let is_rootfs_leaf = rootfs_dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "rootfs");
    if !is_rootfs_leaf {
        return None;
    }
    let instance_dir = rootfs_dir.parent()?;
    let instances_root = instance_dir.parent()?;
    if instances_root.as_os_str().is_empty() {
        None
    } else {
        Some(instances_root.to_path_buf())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_required_worker_cli_flags() {
        let args = WorkerArgs::try_parse_from([
            "zydra-worker",
            "--instance-id",
            "zyd-abc123",
            "--profile",
            "/tmp/inst/profile.json",
            "--rootfs",
            "/tmp/inst/rootfs",
            "--headless",
            "--sandbox",
            "--jdwp-port",
            "8701",
        ])
        .expect("parse CLI args");

        assert_eq!(args.instance_id, "zyd-abc123");
        assert_eq!(args.profile, PathBuf::from("/tmp/inst/profile.json"));
        assert_eq!(args.rootfs, PathBuf::from("/tmp/inst/rootfs"));
        assert!(args.headless);
        assert!(args.sandbox);
        assert_eq!(args.jdwp_port, Some(8701));
    }

    #[test]
    fn infers_instances_root_from_standard_layout() {
        let rootfs = Path::new("/Users/dev/.zydra/instances/zyd-123/rootfs");
        assert_eq!(
            infer_instances_root(rootfs),
            Some(PathBuf::from("/Users/dev/.zydra/instances"))
        );
        assert_eq!(infer_instances_root(Path::new("/tmp/custom_dir")), None);
    }
}
