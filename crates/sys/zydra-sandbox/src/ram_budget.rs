//! Host RAM introspection (`sysctlbyname("hw.memsize")`), per-process RSS tracking
//! (`proc_pidinfo` / `getrusage`), and 75% fleet RAM budget guardrails.

use std::collections::BTreeMap;
use std::ffi::CString;
use std::sync::Mutex;
use zydra_types::{
    InstanceId, RamBudgetStatus, ZydraError, ZydraResult, DEFAULT_INSTANCE_MAX_RAM_MB,
};

/// Fraction of host physical RAM allocated to Zydra's safe fleet budget (75%).
pub const FLEET_RAM_BUDGET_NUMERATOR: u64 = 3;
pub const FLEET_RAM_BUDGET_DENOMINATOR: u64 = 4;

const FALLBACK_HOST_RAM_MB: u64 = 16_384;
const BYTES_PER_MIB: u64 = 1024 * 1024;

/// Query total host physical RAM in MiB via `sysctlbyname("hw.memsize")` on macOS.
pub fn host_total_ram_mb() -> u64 {
    #[cfg(target_os = "macos")]
    {
        if let Ok(bytes) = query_macos_hw_memsize() {
            return bytes / BYTES_PER_MIB;
        }
    }
    FALLBACK_HOST_RAM_MB
}

#[cfg(target_os = "macos")]
fn query_macos_hw_memsize() -> ZydraResult<u64> {
    let name = CString::new("hw.memsize")
        .map_err(|e| ZydraError::Internal(format!("invalid sysctl key: {e}")))?;
    let mut mem_bytes: u64 = 0;
    let mut size = std::mem::size_of::<u64>();

    // SAFETY: `mem_bytes` is a valid aligned `u64` buffer with exact byte size in `size`.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&mut mem_bytes as *mut u64).cast::<libc::c_void>(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return Err(ZydraError::Io(std::io::Error::last_os_error()));
    }
    Ok(mem_bytes)
}

/// Query resident set size (RSS) in bytes for a specific process ID on macOS using `proc_pidinfo`.
pub fn process_rss_bytes(pid: u32) -> ZydraResult<u64> {
    #[cfg(target_os = "macos")]
    {
        let mut info: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
        // SAFETY: `info` is a valid zero-initialized `libc::proc_taskinfo` matching `PROC_PIDTASKINFO`.
        let ret = unsafe {
            libc::proc_pidinfo(
                pid as libc::c_int,
                libc::PROC_PIDTASKINFO,
                0,
                (&mut info as *mut libc::proc_taskinfo).cast::<libc::c_void>(),
                size,
            )
        };
        if ret <= 0 {
            return Err(ZydraError::Io(std::io::Error::last_os_error()));
        }
        Ok(info.pti_resident_size)
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        current_process_max_rss_bytes()
    }
}

/// Query maximum resident set size (in bytes) of the current process via `getrusage(RUSAGE_SELF)`.
pub fn current_process_max_rss_bytes() -> ZydraResult<u64> {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `usage` is a valid `libc::rusage` buffer.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } != 0 {
        return Err(ZydraError::Io(std::io::Error::last_os_error()));
    }
    let raw = u64::try_from(usage.ru_maxrss).unwrap_or(0);
    #[cfg(target_os = "macos")]
    {
        // macOS reports `ru_maxrss` in bytes.
        Ok(raw)
    }
    #[cfg(not(target_os = "macos"))]
    {
        // Linux/BSD generally report `ru_maxrss` in kilobytes.
        Ok(raw.saturating_mul(1024))
    }
}

#[derive(Debug, Clone)]
struct TrackedInstance {
    pid: Option<u32>,
    reserved_mb: u64,
    observed_rss_mb: Option<u64>,
}

impl TrackedInstance {
    fn effective_mb(&self) -> u64 {
        match self.observed_rss_mb {
            Some(rss) => rss.max(self.reserved_mb),
            None => self.reserved_mb,
        }
    }
}

/// Fleet-wide RAM budget enforcer ensuring 10–20+ lightweight Android instances fit safely on
/// 16 GB Apple Silicon Macs (75% host RAM cap) unless overridden with `force == true`.
#[derive(Debug)]
pub struct RamBudgetTracker {
    host_total_mb: u64,
    default_instance_ram_mb: u64,
    tracked: Mutex<BTreeMap<InstanceId, TrackedInstance>>,
}

impl Default for RamBudgetTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl RamBudgetTracker {
    /// Create a tracker backed by real host RAM detected via `sysctlbyname("hw.memsize")`.
    pub fn new() -> Self {
        Self::with_host_ram_mb(host_total_ram_mb())
    }

    /// Create a tracker with an explicit host RAM size in MiB (useful for deterministic tests).
    pub fn with_host_ram_mb(host_total_mb: u64) -> Self {
        Self {
            host_total_mb,
            default_instance_ram_mb: u64::from(DEFAULT_INSTANCE_MAX_RAM_MB),
            tracked: Mutex::new(BTreeMap::new()),
        }
    }

    /// Override the assumed per-instance baseline MiB used for `max_recommended_instances`.
    pub fn with_default_instance_ram_mb(mut self, mb: u64) -> Self {
        self.default_instance_ram_mb = mb.max(1);
        self
    }

    /// Safe fleet RAM budget in MiB (75% of host physical RAM).
    pub fn budget_mb(&self) -> u64 {
        self.host_total_mb * FLEET_RAM_BUDGET_NUMERATOR / FLEET_RAM_BUDGET_DENOMINATOR
    }

    /// Return the current [`RamBudgetStatus`] snapshot across all tracked instances.
    pub fn status(&self) -> RamBudgetStatus {
        let guard = self.tracked.lock().expect("ram budget mutex poisoned");
        self.compute_status(&guard)
    }

    /// Check whether launching an instance requiring `requested_mb` fits within the 75% fleet
    /// budget. Fails with [`ZydraError::ResourceExhausted`] when exceeded unless `force == true`.
    pub fn check_can_launch(&self, requested_mb: u64, force: bool) -> ZydraResult<RamBudgetStatus> {
        let guard = self.tracked.lock().expect("ram budget mutex poisoned");
        let status = self.compute_status(&guard);
        let projected = status.used_mb.saturating_add(requested_mb);
        if projected > status.budget_mb && !force {
            return Err(ZydraError::ResourceExhausted(format!(
                "RAM budget exceeded: projected {} MiB > budget {} MiB (host {} MiB, {} running instances); pass force=true to override",
                projected, status.budget_mb, status.host_total_mb, status.running_instances
            )));
        }
        Ok(status)
    }

    /// Register a launching/running instance and reserve its RAM budget atomically.
    ///
    /// Rejects launches that would exceed the 75% fleet budget unless `force == true`.
    pub fn register_instance(
        &self,
        instance_id: InstanceId,
        pid: Option<u32>,
        reserved_mb: u64,
        force: bool,
    ) -> ZydraResult<RamBudgetStatus> {
        let mut guard = self.tracked.lock().expect("ram budget mutex poisoned");
        let existing_mb = guard
            .get(&instance_id)
            .map(TrackedInstance::effective_mb)
            .unwrap_or(0);
        let current_used: u64 = guard.values().map(TrackedInstance::effective_mb).sum();
        let projected = current_used
            .saturating_sub(existing_mb)
            .saturating_add(reserved_mb);
        let budget = self.budget_mb();

        if projected > budget && !force {
            return Err(ZydraError::ResourceExhausted(format!(
                "cannot launch instance {}: projected {} MiB exceeds 75% fleet RAM budget {} MiB ({} MiB host RAM); set force=true to override",
                instance_id, projected, budget, self.host_total_mb
            )));
        }

        let observed_rss_mb = pid.and_then(|p| process_rss_bytes(p).ok()).map(bytes_to_mib_ceil);
        guard.insert(
            instance_id,
            TrackedInstance {
                pid,
                reserved_mb,
                observed_rss_mb,
            },
        );
        Ok(self.compute_status(&guard))
    }

    /// Manually update an instance's observed RSS in MiB.
    pub fn update_instance_rss_mb(&self, instance_id: &InstanceId, rss_mb: u64) {
        let mut guard = self.tracked.lock().expect("ram budget mutex poisoned");
        if let Some(entry) = guard.get_mut(instance_id) {
            entry.observed_rss_mb = Some(rss_mb);
        }
    }

    /// Refresh live RSS from macOS `proc_pidinfo` for every tracked instance that has a PID.
    pub fn refresh_live_rss(&self) {
        let mut guard = self.tracked.lock().expect("ram budget mutex poisoned");
        for entry in guard.values_mut() {
            if let Some(pid) = entry.pid {
                if let Ok(bytes) = process_rss_bytes(pid) {
                    entry.observed_rss_mb = Some(bytes_to_mib_ceil(bytes));
                }
            }
        }
    }

    /// Remove a stopped instance from the active RAM budget.
    pub fn unregister_instance(&self, instance_id: &InstanceId) {
        let mut guard = self.tracked.lock().expect("ram budget mutex poisoned");
        guard.remove(instance_id);
    }

    fn compute_status(&self, tracked: &BTreeMap<InstanceId, TrackedInstance>) -> RamBudgetStatus {
        let budget_mb = self.budget_mb();
        let used_mb: u64 = tracked.values().map(TrackedInstance::effective_mb).sum();
        let available_mb = budget_mb.saturating_sub(used_mb);
        let max_recommended_instances =
            usize::try_from(budget_mb / self.default_instance_ram_mb.max(1)).unwrap_or(0);

        RamBudgetStatus {
            host_total_mb: self.host_total_mb,
            budget_mb,
            used_mb,
            available_mb,
            running_instances: tracked.len(),
            max_recommended_instances,
        }
    }
}

fn bytes_to_mib_ceil(bytes: u64) -> u64 {
    if bytes == 0 {
        0
    } else {
        bytes.div_ceil(BYTES_PER_MIB)
    }
}
