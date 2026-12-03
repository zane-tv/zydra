//! macOS Seatbelt SBPL profile generation, `sandbox_init` FFI, and `setrlimit` enforcement.

use std::collections::BTreeSet;
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use zydra_abi::SandboxEnforcer;
use zydra_types::{ResourceLimits, ZydraError, ZydraResult};

#[cfg(target_os = "macos")]
mod darwin {
    use libc::{c_char, c_int};

    extern "C" {
        /// Apply a Seatbelt SBPL profile to the current process (irreversible).
        pub fn sandbox_init(
            profile: *const c_char,
            flags: u64,
            errorbuf: *mut *mut c_char,
        ) -> c_int;

        /// Free the error buffer allocated by `sandbox_init`.
        pub fn sandbox_free_error(errorbuf: *mut c_char);
    }
}

/// macOS Seatbelt SBPL sandbox & POSIX `rlimit` enforcer for Zydra worker processes.
#[derive(Debug, Clone)]
pub struct MacOsSandbox {
    home_dir: Option<PathBuf>,
    instances_root: Option<PathBuf>,
    runtime_bundle_dirs: Vec<PathBuf>,
}

impl Default for MacOsSandbox {
    fn default() -> Self {
        Self::new()
    }
}

impl MacOsSandbox {
    /// Construct a `MacOsSandbox` using `$HOME`, `~/.zydra/instances`, and the current
    /// executable's directory as the read-only Zydra runtime bundle.
    pub fn new() -> Self {
        let home_dir = std::env::var_os("HOME").map(PathBuf::from);
        let instances_root = home_dir
            .as_ref()
            .map(|h| h.join(".zydra").join("instances"));

        let mut runtime_bundle_dirs = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                runtime_bundle_dirs.push(dir.to_path_buf());
            }
        }

        Self {
            home_dir,
            instances_root,
            runtime_bundle_dirs,
        }
    }

    /// Override the detected host `$HOME` directory (useful for deterministic testing).
    pub fn with_home_dir(mut self, home_dir: PathBuf) -> Self {
        self.home_dir = Some(home_dir);
        self
    }

    /// Override the Zydra instances root directory whose sibling instances are denied.
    pub fn with_instances_root(mut self, instances_root: PathBuf) -> Self {
        self.instances_root = Some(instances_root);
        self
    }

    /// Add a read-only Zydra runtime bundle directory permitted inside the sandbox.
    pub fn with_runtime_bundle_dir(mut self, dir: PathBuf) -> Self {
        self.runtime_bundle_dirs.push(dir);
        self
    }

    /// Validate a generated SBPL profile in a child process via `/usr/bin/sandbox-exec -p <sbpl> /usr/bin/true`.
    ///
    /// This verifies both Seatbelt compiler syntax and minimal process startup permissions
    /// without permanently sandboxing the caller process.
    pub fn validate_profile_syntax(
        &self,
        rootfs_dir: &Path,
        allow_network: bool,
    ) -> ZydraResult<()> {
        let output = self.run_sandboxed_command(rootfs_dir, allow_network, "/usr/bin/true", &[])?;
        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(ZydraError::Sandbox(format!(
                "sandbox-exec profile validation failed (status {}): {}",
                output.status,
                stderr.trim()
            )))
        }
    }

    /// Execute an external command inside a child process constrained by the generated SBPL profile.
    pub fn run_sandboxed_command(
        &self,
        rootfs_dir: &Path,
        allow_network: bool,
        program: &str,
        args: &[&str],
    ) -> ZydraResult<Output> {
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (rootfs_dir, allow_network, program, args);
            return Err(ZydraError::Sandbox(
                "sandbox-exec is only supported on macOS".to_string(),
            ));
        }

        #[cfg(target_os = "macos")]
        {
            let sbpl = self.generate_sbpl_profile(rootfs_dir, allow_network);
            let output = Command::new("/usr/bin/sandbox-exec")
                .arg("-p")
                .arg(&sbpl)
                .arg(program)
                .args(args)
                .output()
                .map_err(|e| {
                    ZydraError::Sandbox(format!("failed to invoke /usr/bin/sandbox-exec: {e}"))
                })?;
            Ok(output)
        }
    }
}

impl SandboxEnforcer for MacOsSandbox {
    fn generate_sbpl_profile(&self, rootfs_dir: &Path, allow_network: bool) -> String {
        let mut out = String::with_capacity(2048);

        out.push_str("(version 1)\n");
        out.push_str("(deny default)\n\n");

        // Process execution, signals, and sysctl reads needed for Mach/dyld/Rust workers.
        out.push_str("(allow process-exec\n");
        out.push_str("    (subpath \"/usr/bin\")\n");
        out.push_str("    (subpath \"/bin\")\n");
        out.push_str("    (subpath \"/System/Library\")\n");
        for dir in collect_path_variants(&self.runtime_bundle_dirs) {
            out.push_str(&format!("    (subpath \"{}\")\n", escape_sbpl(&dir)));
        }
        out.push_str(")\n");
        out.push_str("(allow process-fork)\n");
        out.push_str("(allow process-info* (target self))\n");
        out.push_str("(allow signal (target self))\n");
        out.push_str("(allow sysctl-read)\n");
        out.push_str("(allow file-read-metadata)\n\n");

        // Read-only system libraries, dyld cryptexes, and Zydra runtime bundle.
        out.push_str("(allow file-map-executable\n");
        out.push_str("    (subpath \"/System/Library\")\n");
        out.push_str("    (subpath \"/System/Cryptexes\")\n");
        out.push_str("    (subpath \"/System/Volumes/Preboot/Cryptexes\")\n");
        out.push_str("    (subpath \"/usr/lib\")\n");
        out.push_str("    (subpath \"/usr/bin\")\n");
        out.push_str("    (subpath \"/bin\")\n");
        for dir in collect_path_variants(&self.runtime_bundle_dirs) {
            out.push_str(&format!("    (subpath \"{}\")\n", escape_sbpl(&dir)));
        }
        out.push_str(")\n\n");

        out.push_str("(allow file-read*\n");
        out.push_str("    (subpath \"/System/Library\")\n");
        out.push_str("    (subpath \"/System/Cryptexes\")\n");
        out.push_str("    (subpath \"/System/Volumes/Preboot/Cryptexes\")\n");
        out.push_str("    (subpath \"/usr/lib\")\n");
        out.push_str("    (subpath \"/usr/share\")\n");
        out.push_str("    (subpath \"/usr/bin\")\n");
        out.push_str("    (subpath \"/bin\")\n");
        out.push_str("    (subpath \"/Library/Preferences\")\n");
        out.push_str("    (subpath \"/private/var/db/dyld\")\n");
        out.push_str("    (literal \"/dev/null\")\n");
        out.push_str("    (literal \"/dev/zero\")\n");
        out.push_str("    (literal \"/dev/random\")\n");
        out.push_str("    (literal \"/dev/urandom\")\n");
        out.push_str("    (literal \"/dev/dtracehelper\")\n");
        out.push_str("    (literal \"/\")\n");
        out.push_str("    (literal \"/private\")\n");
        out.push_str("    (literal \"/private/var\")\n");
        out.push_str("    (literal \"/var\")\n");
        for dir in collect_path_variants(&self.runtime_bundle_dirs) {
            out.push_str(&format!("    (subpath \"{}\")\n", escape_sbpl(&dir)));
        }
        out.push_str(")\n");
        out.push_str("(allow file-write*\n");
        out.push_str("    (literal \"/dev/null\")\n");
        out.push_str("    (literal \"/dev/zero\")\n");
        out.push_str(")\n\n");

        // Mach IPC & IOKit user clients required for IOSurface / Metal GPU rendering.
        out.push_str("(allow mach-lookup\n");
        out.push_str("    (global-name \"com.apple.SystemConfiguration.configd\")\n");
        out.push_str("    (global-name \"com.apple.CoreServices.coreservicesd\")\n");
        out.push_str("    (global-name \"com.apple.MTLCompilerService\")\n");
        out.push_str("    (global-name \"com.apple.windowserver.active\")\n");
        out.push_str("    (global-name \"com.apple.CARenderServer\")\n");
        out.push_str("    (global-name \"com.apple.iohideventsystem\")\n");
        out.push_str("    (global-name \"com.apple.audio.AudioComponentRegistrar\")\n");
        out.push_str("    (global-name-prefix \"com.apple.metal\")\n");
        out.push_str("    (global-name-prefix \"com.apple.gpu\")\n");
        out.push_str("    (global-name-prefix \"com.apple.IOSurface\")\n");
        out.push_str(")\n");
        out.push_str("(allow iokit-open\n");
        out.push_str("    (iokit-user-client-class \"IOSurfaceRootUserClient\")\n");
        out.push_str("    (iokit-user-client-class \"AGXDeviceUserClient\")\n");
        out.push_str("    (iokit-user-client-class \"IOAccelerator\")\n");
        out.push_str(")\n\n");

        // Optional network policy.
        if allow_network {
            out.push_str("(allow network-outbound)\n");
            out.push_str("(allow network-inbound)\n");
            out.push_str("(allow network-bind)\n");
            out.push_str("(allow system-socket)\n\n");
        } else {
            out.push_str("(deny network*)\n\n");
        }

        // Deny all sibling instances under `~/.zydra/instances/` BEFORE allowing this instance's
        // `rootfs_dir` (in Seatbelt SBPL, the last matching rule takes precedence).
        if let Some(instances_root) = &self.instances_root {
            let variants = collect_path_variants(std::slice::from_ref(instances_root));
            if !variants.is_empty() {
                out.push_str("(deny file-read* file-write*\n");
                for p in variants {
                    out.push_str(&format!("    (subpath \"{}\")\n", escape_sbpl(&p)));
                }
                out.push_str(")\n\n");
            }
        }

        // Permit read-write ONLY inside this instance's jailed `rootfs_dir`.
        let rootfs_variants = collect_path_variants(&[rootfs_dir.to_path_buf()]);
        if !rootfs_variants.is_empty() {
            out.push_str("(allow file-read* file-write*\n");
            for p in rootfs_variants {
                out.push_str(&format!("    (subpath \"{}\")\n", escape_sbpl(&p)));
            }
            out.push_str(")\n\n");
        }

        // Unconditionally deny sensitive host user directories and Keychains LAST so they can
        // never be accessed even if misconfigured.
        let mut sensitive = Vec::new();
        sensitive.push(PathBuf::from("/Library/Keychains"));
        if let Some(home) = &self.home_dir {
            for rel in [
                "Desktop",
                "Documents",
                "Downloads",
                ".ssh",
                "Library/Keychains",
            ] {
                sensitive.push(home.join(rel));
            }
        }
        let sensitive_variants = collect_path_variants(&sensitive);
        out.push_str("(deny file-read* file-write*\n");
        for p in sensitive_variants {
            out.push_str(&format!("    (subpath \"{}\")\n", escape_sbpl(&p)));
        }
        out.push_str(")\n");

        out
    }

    fn apply_current_process(&self, rootfs_dir: &Path, allow_network: bool) -> ZydraResult<()> {
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (rootfs_dir, allow_network);
            return Err(ZydraError::Sandbox(
                "Seatbelt sandbox_init is only supported on macOS".to_string(),
            ));
        }

        #[cfg(target_os = "macos")]
        {
            let sbpl = self.generate_sbpl_profile(rootfs_dir, allow_network);
            let c_profile = CString::new(sbpl).map_err(|e| {
                ZydraError::Sandbox(format!("SBPL profile contains interior NUL byte: {e}"))
            })?;

            let mut err_ptr: *mut libc::c_char = std::ptr::null_mut();
            // SAFETY: `c_profile` is a valid NUL-terminated SBPL string; `flags = 0` tells
            // Seatbelt to compile `c_profile` as inline SBPL; `err_ptr` receives an optional
            // heap-allocated diagnostic string released via `sandbox_free_error`.
            let rc = unsafe { darwin::sandbox_init(c_profile.as_ptr(), 0, &mut err_ptr) };

            if rc != 0 {
                let message = if !err_ptr.is_null() {
                    // SAFETY: `sandbox_init` populated `err_ptr` with a NUL-terminated C string.
                    let msg = unsafe { std::ffi::CStr::from_ptr(err_ptr) }
                        .to_string_lossy()
                        .into_owned();
                    unsafe { darwin::sandbox_free_error(err_ptr) };
                    msg
                } else {
                    format!("sandbox_init returned error code {rc}")
                };
                return Err(ZydraError::Sandbox(message));
            }

            if !err_ptr.is_null() {
                // SAFETY: Free any warning/error buffer allocated by `sandbox_init`.
                unsafe { darwin::sandbox_free_error(err_ptr) };
            }

            tracing::info!(
                rootfs = %rootfs_dir.display(),
                allow_network,
                "applied macOS Seatbelt sandbox to current process"
            );
            Ok(())
        }
    }

    fn enforce_rlimits(&self, limits: &ResourceLimits) -> ZydraResult<()> {
        if limits.max_open_fds == 0 {
            return Err(ZydraError::Usage(
                "max_open_fds must be greater than zero".to_string(),
            ));
        }
        if limits.max_ram_mb == 0 {
            return Err(ZydraError::Usage(
                "max_ram_mb must be greater than zero".to_string(),
            ));
        }

        // Tighten soft file-descriptor limit (clamped to current hard limit to avoid EPERM).
        set_soft_rlimit(libc::RLIMIT_NOFILE, u64::from(limits.max_open_fds))?;

        // Prevent sandboxed worker crashes from dumping core files onto the host disk.
        let _ = set_soft_rlimit(libc::RLIMIT_CORE, 0);

        // Apply best-effort kernel memory guardrail via `RLIMIT_DATA` / `RLIMIT_AS`.
        // Note: on Apple Silicon macOS XNU, `setrlimit(RLIMIT_DATA | RLIMIT_AS)` returns `EINVAL`
        // whenever the requested byte cap is below the dyld shared-cache virtual mapping floor
        // (~256+ GiB); physical RSS limits are enforced concurrently by `RamBudgetTracker`.
        let ram_bytes = u64::from(limits.max_ram_mb).saturating_mul(1024 * 1024);
        apply_best_effort_memory_rlimit(libc::RLIMIT_DATA, "RLIMIT_DATA", ram_bytes)?;
        apply_best_effort_memory_rlimit(libc::RLIMIT_AS, "RLIMIT_AS", ram_bytes)?;

        Ok(())
    }
}

#[cfg(unix)]
fn apply_best_effort_memory_rlimit(
    resource: libc::c_int,
    name: &str,
    desired_bytes: u64,
) -> ZydraResult<()> {
    match set_soft_rlimit_raw(resource, desired_bytes) {
        Ok(()) => Ok(()),
        Err(err) if err.raw_os_error() == Some(libc::EINVAL) => {
            tracing::debug!(
                resource = name,
                desired_bytes,
                "kernel rejected memory rlimit below virtual reservation floor (EINVAL); physical RSS enforced by RamBudgetTracker"
            );
            Ok(())
        }
        Err(err) => Err(ZydraError::Sandbox(format!(
            "setrlimit({name}, {desired_bytes}) failed: {err}"
        ))),
    }
}

#[cfg(unix)]
fn set_soft_rlimit(resource: libc::c_int, desired_soft: u64) -> ZydraResult<()> {
    set_soft_rlimit_raw(resource, desired_soft).map_err(|err| {
        ZydraError::Sandbox(format!(
            "setrlimit({resource}, {desired_soft}) failed: {err}"
        ))
    })
}

#[cfg(unix)]
fn set_soft_rlimit_raw(resource: libc::c_int, desired_soft: u64) -> std::io::Result<()> {
    let mut current = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `current` is a valid initialized `libc::rlimit` struct.
    if unsafe { libc::getrlimit(resource, &mut current) } != 0 {
        return Err(std::io::Error::last_os_error());
    }

    let desired = desired_soft as libc::rlim_t;
    let clamped_soft = if current.rlim_max == libc::RLIM_INFINITY {
        desired
    } else {
        desired.min(current.rlim_max)
    };

    let updated = libc::rlimit {
        rlim_cur: clamped_soft,
        rlim_max: current.rlim_max,
    };

    // SAFETY: `updated` has `rlim_cur <= rlim_max` and `rlim_max` is unchanged.
    if unsafe { libc::setrlimit(resource, &updated) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Collect both raw and canonicalized path strings (handling macOS `/var` -> `/private/var`
/// and `/tmp` -> `/private/tmp` symlinks cleanly).
fn collect_path_variants(paths: &[PathBuf]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for path in paths {
        if let Some(s) = path.to_str() {
            if !s.is_empty() {
                set.insert(s.to_string());
            }
        }
        if let Ok(canon) = fs::canonicalize(path) {
            if let Some(s) = canon.to_str() {
                if !s.is_empty() {
                    set.insert(s.to_string());
                }
            }
        } else if let Some(parent) = path.parent() {
            // Even if leaf doesn't exist yet (e.g. ~/.ssh or fresh rootfs), canonicalize parent.
            if let (Ok(canon_parent), Some(leaf)) = (fs::canonicalize(parent), path.file_name()) {
                let joined = canon_parent.join(leaf);
                if let Some(s) = joined.to_str() {
                    if !s.is_empty() {
                        set.insert(s.to_string());
                    }
                }
            }
        }
    }
    set.into_iter().collect()
}

fn escape_sbpl(path: &str) -> String {
    path.replace('\\', "\\\\").replace('"', "\\\"")
}
