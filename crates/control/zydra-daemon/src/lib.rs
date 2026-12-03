//! `zydra-daemon` — Control plane daemon implementing `InstanceController`,
//! profile persistence, single-writer locks, deterministic port allocation,
//! global RAM budget guards, APFS CoW snapshots/clones, AI agent pool leases,
//! and a newline-delimited JSON-RPC 2.0 Unix domain socket server.

pub mod hooks;
pub mod rpc;

use async_trait::async_trait;
use chrono::{Duration, Utc};
use dashmap::DashMap;
use parking_lot::Mutex;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use tracing::{debug, info, warn};
use uuid::Uuid;
use zydra_abi::InstanceController;
use zydra_proto::{
    default_home_dir, CloneInstanceParams, CreateInstanceParams, DaemonStatus,
    InstallPackageParams, LeaseAcquireParams, ScreenCaptureResult, StartInstanceParams,
    SurfaceDescriptor, WorkerCommand, DEFAULT_ADB_BASE_PORT, DEFAULT_ADB_SERVER_PORT,
    DEFAULT_API_PORT, DEFAULT_JDWP_BASE_PORT,
};
use zydra_types::{
    DeviceIdentity, GpsPoint, HookSpec, HttpTrafficEntry, InputEvent, InstalledPackage, InstanceId,
    InstanceMetrics, InstanceProfile, InstanceStatus, LaunchMode, LeaseInfo, LogEntry,
    NetworkProfile, RamBudgetStatus, SensorState, SnapshotInfo, UiNode, ZydraError, ZydraResult,
    DEFAULT_INSTANCE_MAX_RAM_MB,
};

pub use hooks::{
    ApkMetadata, DefaultStorageOps, InMemoryMediaHooks, InProcessWorker, LocalWorkerLauncher,
    MediaHooks, StorageOps, WorkerHandle, WorkerLauncher,
};
pub use rpc::{dispatch_rpc, run_unix_socket_server, serve_unix_socket};

const DEFAULT_LEASE_TTL_SECS: u64 = 300;
const PROFILE_FILE_NAME: &str = "profile.json";
const SNAPSHOTS_FILE_NAME: &str = "snapshots.json";
const HOOKS_FILE_NAME: &str = "hooks.json";

/// Runtime configuration for `ZydraDaemon`.
#[derive(Debug, Clone)]
pub struct DaemonConfig {
    pub home_dir: PathBuf,
    pub socket_path: PathBuf,
    pub api_bind: String,
    pub adb_server_port: Option<u16>,
    /// Optional explicit override for global RAM budget in MB.
    /// Defaults to 70% of detected host RAM.
    pub ram_budget_mb: Option<u64>,
    pub adb_base_port: u16,
    pub jdwp_base_port: u16,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        let home_dir = default_home_dir();
        let socket_path = home_dir.join("daemon.sock");
        Self {
            home_dir,
            socket_path,
            api_bind: format!("127.0.0.1:{}", DEFAULT_API_PORT),
            adb_server_port: Some(DEFAULT_ADB_SERVER_PORT),
            ram_budget_mb: None,
            adb_base_port: DEFAULT_ADB_BASE_PORT,
            jdwp_base_port: DEFAULT_JDWP_BASE_PORT,
        }
    }
}

impl DaemonConfig {
    pub fn with_home(home_dir: impl Into<PathBuf>) -> Self {
        let home_dir = home_dir.into();
        let socket_path = home_dir.join("daemon.sock");
        Self {
            home_dir,
            socket_path,
            ..Self::default()
        }
    }
}

/// RAII guard for a per-instance single-writer lock.
pub struct InstanceLockGuard {
    id: InstanceId,
    locks: Arc<Mutex<HashSet<InstanceId>>>,
}

impl Drop for InstanceLockGuard {
    fn drop(&mut self) {
        self.locks.lock().remove(&self.id);
    }
}

struct PortAllocator {
    adb_base: u16,
    jdwp_base: u16,
    adb_in_use: BTreeSet<u16>,
    jdwp_in_use: BTreeSet<u16>,
}

impl PortAllocator {
    fn new(adb_base: u16, jdwp_base: u16) -> Self {
        Self {
            adb_base,
            jdwp_base,
            adb_in_use: BTreeSet::new(),
            jdwp_in_use: BTreeSet::new(),
        }
    }

    fn alloc_adb(&mut self, preferred: Option<u16>) -> u16 {
        if let Some(p) = preferred {
            if p >= self.adb_base && self.adb_in_use.insert(p) {
                return p;
            }
        }
        let mut candidate = self.adb_base;
        while !self.adb_in_use.insert(candidate) {
            candidate = candidate.saturating_add(1);
        }
        candidate
    }

    fn alloc_jdwp(&mut self, preferred: Option<u16>) -> u16 {
        if let Some(p) = preferred {
            if p >= self.jdwp_base && self.jdwp_in_use.insert(p) {
                return p;
            }
        }
        let mut candidate = self.jdwp_base;
        while !self.jdwp_in_use.insert(candidate) {
            candidate = candidate.saturating_add(1);
        }
        candidate
    }

    fn release_adb(&mut self, port: Option<u16>) {
        if let Some(p) = port {
            self.adb_in_use.remove(&p);
        }
    }

    fn release_jdwp(&mut self, port: Option<u16>) {
        if let Some(p) = port {
            self.jdwp_in_use.remove(&p);
        }
    }
}

/// Central Zydra control plane daemon.
pub struct ZydraDaemon {
    config: DaemonConfig,
    started_at: Instant,
    worker_launcher: Arc<dyn WorkerLauncher>,
    storage: Arc<dyn StorageOps>,
    media: Arc<dyn MediaHooks>,
    instances: DashMap<InstanceId, InstanceProfile>,
    workers: DashMap<InstanceId, Arc<dyn WorkerHandle>>,
    snapshots: DashMap<InstanceId, Vec<SnapshotInfo>>,
    hooks: DashMap<InstanceId, Vec<HookSpec>>,
    leases: DashMap<String, LeaseInfo>,
    write_locks: Arc<Mutex<HashSet<InstanceId>>>,
    ports: Mutex<PortAllocator>,
}

impl ZydraDaemon {
    /// Create a daemon using the built-in standalone `LocalWorkerLauncher`, `DefaultStorageOps`,
    /// and `InMemoryMediaHooks`. Loads any persisted profiles under `<home>/instances/`.
    pub fn new(config: DaemonConfig) -> ZydraResult<Self> {
        Self::with_hooks(
            config,
            Arc::new(LocalWorkerLauncher::new()),
            Arc::new(DefaultStorageOps::new()),
            Arc::new(InMemoryMediaHooks::new()),
        )
    }

    /// Create a daemon with custom pluggable worker launcher, storage/APFS/APK/RAM ops, and media hooks.
    pub fn with_hooks(
        config: DaemonConfig,
        worker_launcher: Arc<dyn WorkerLauncher>,
        storage: Arc<dyn StorageOps>,
        media: Arc<dyn MediaHooks>,
    ) -> ZydraResult<Self> {
        std::fs::create_dir_all(config.home_dir.join("instances"))?;

        let daemon = Self {
            ports: Mutex::new(PortAllocator::new(
                config.adb_base_port,
                config.jdwp_base_port,
            )),
            config,
            started_at: Instant::now(),
            worker_launcher,
            storage,
            media,
            instances: DashMap::new(),
            workers: DashMap::new(),
            snapshots: DashMap::new(),
            hooks: DashMap::new(),
            leases: DashMap::new(),
            write_locks: Arc::new(Mutex::new(HashSet::new())),
        };

        daemon.load_persisted_state()?;
        Ok(daemon)
    }

    pub fn config(&self) -> &DaemonConfig {
        &self.config
    }

    pub fn socket_path(&self) -> &Path {
        &self.config.socket_path
    }

    pub fn api_port(&self) -> u16 {
        self.config
            .api_bind
            .rsplit(':')
            .next()
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(DEFAULT_API_PORT)
    }

    pub fn adb_server_port(&self) -> Option<u16> {
        self.config.adb_server_port
    }

    /// Acquire the single-writer lock for an instance. Returns `ZydraError::Busy` immediately on conflict.
    pub fn try_acquire_instance_lock(&self, id: &InstanceId) -> ZydraResult<InstanceLockGuard> {
        let mut set = self.write_locks.lock();
        if !set.insert(id.clone()) {
            return Err(ZydraError::Busy(format!(
                "instance '{}' is busy with another operation",
                id
            )));
        }
        Ok(InstanceLockGuard {
            id: id.clone(),
            locks: Arc::clone(&self.write_locks),
        })
    }

    fn instances_root(&self) -> PathBuf {
        self.config.home_dir.join("instances")
    }

    fn instance_dir(&self, id: &InstanceId) -> PathBuf {
        self.instances_root().join(id.as_str())
    }

    fn profile_path(&self, id: &InstanceId) -> PathBuf {
        self.instance_dir(id).join(PROFILE_FILE_NAME)
    }

    fn snapshots_dir(&self, id: &InstanceId) -> PathBuf {
        self.instance_dir(id).join("snapshots")
    }

    fn snapshots_meta_path(&self, id: &InstanceId) -> PathBuf {
        self.instance_dir(id).join(SNAPSHOTS_FILE_NAME)
    }

    fn hooks_meta_path(&self, id: &InstanceId) -> PathBuf {
        self.instance_dir(id).join(HOOKS_FILE_NAME)
    }

    fn persist_profile(&self, profile: &InstanceProfile) -> ZydraResult<()> {
        let dir = self.instance_dir(&profile.id);
        std::fs::create_dir_all(&dir)?;
        let bytes = serde_json::to_vec_pretty(profile)
            .map_err(|err| ZydraError::Internal(format!("serialize profile: {}", err)))?;
        let tmp = dir.join("profile.json.tmp");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(tmp, self.profile_path(&profile.id))?;
        Ok(())
    }

    fn persist_snapshots(&self, id: &InstanceId, snaps: &[SnapshotInfo]) -> ZydraResult<()> {
        let dir = self.instance_dir(id);
        std::fs::create_dir_all(&dir)?;
        let bytes = serde_json::to_vec_pretty(snaps)
            .map_err(|err| ZydraError::Internal(format!("serialize snapshots: {}", err)))?;
        std::fs::write(self.snapshots_meta_path(id), bytes)?;
        Ok(())
    }

    fn persist_hooks(&self, id: &InstanceId, hooks: &[HookSpec]) -> ZydraResult<()> {
        let dir = self.instance_dir(id);
        std::fs::create_dir_all(&dir)?;
        let bytes = serde_json::to_vec_pretty(hooks)
            .map_err(|err| ZydraError::Internal(format!("serialize hooks: {}", err)))?;
        std::fs::write(self.hooks_meta_path(id), bytes)?;
        Ok(())
    }

    fn load_persisted_state(&self) -> ZydraResult<()> {
        let root = self.instances_root();
        if !root.exists() {
            return Ok(());
        }
        for entry in std::fs::read_dir(root)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let profile_file = entry.path().join(PROFILE_FILE_NAME);
            if !profile_file.exists() {
                continue;
            }
            let raw = std::fs::read(&profile_file)?;
            match serde_json::from_slice::<InstanceProfile>(&raw) {
                Ok(mut profile) => {
                    // On cold daemon restart, previously running workers are no longer alive.
                    if profile.status != InstanceStatus::Stopped {
                        profile.status = InstanceStatus::Stopped;
                        profile.adb_port = None;
                        profile.jdwp_port = None;
                        let _ = self.persist_profile(&profile);
                    }
                    let id = profile.id.clone();
                    self.instances.insert(id.clone(), profile);

                    let snaps_file = entry.path().join(SNAPSHOTS_FILE_NAME);
                    if snaps_file.exists() {
                        if let Ok(sraw) = std::fs::read(&snaps_file) {
                            if let Ok(snaps) = serde_json::from_slice::<Vec<SnapshotInfo>>(&sraw) {
                                self.snapshots.insert(id.clone(), snaps);
                            }
                        }
                    }

                    let hooks_file = entry.path().join(HOOKS_FILE_NAME);
                    if hooks_file.exists() {
                        if let Ok(hraw) = std::fs::read(&hooks_file) {
                            if let Ok(hooks) = serde_json::from_slice::<Vec<HookSpec>>(&hraw) {
                                self.hooks.insert(id, hooks);
                            }
                        }
                    }
                }
                Err(err) => {
                    warn!(path = %profile_file.display(), error = %err, "skipping corrupt profile.json");
                }
            }
        }
        Ok(())
    }

    fn validate_unique_name(&self, name: &str) -> ZydraResult<String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(ZydraError::Usage(
                "instance name must not be empty".to_string(),
            ));
        }
        if trimmed.len() > 128 {
            return Err(ZydraError::Usage(
                "instance name must be at most 128 characters".to_string(),
            ));
        }
        let lower = trimmed.to_ascii_lowercase();
        for item in self.instances.iter() {
            if item.value().name.to_ascii_lowercase() == lower {
                return Err(ZydraError::Usage(format!(
                    "instance name '{}' already exists (names are case-insensitive)",
                    trimmed
                )));
            }
        }
        Ok(trimmed.to_string())
    }

    fn resolve_id(&self, id_or_name: &str) -> ZydraResult<InstanceId> {
        let key = InstanceId(id_or_name.to_string());
        if self.instances.contains_key(&key) {
            return Ok(key);
        }
        let target_lower = id_or_name.to_ascii_lowercase();
        for item in self.instances.iter() {
            if item.value().name.to_ascii_lowercase() == target_lower {
                return Ok(item.key().clone());
            }
            if item.value().identity.serial.eq_ignore_ascii_case(id_or_name) {
                return Ok(item.key().clone());
            }
        }
        Err(ZydraError::NotFound(format!(
            "instance '{}' not found",
            id_or_name
        )))
    }

    fn compute_ram_budget(&self) -> RamBudgetStatus {
        let host_total_mb = self.storage.host_total_ram_mb().max(512);
        let budget_mb = self
            .config
            .ram_budget_mb
            .unwrap_or_else(|| ((host_total_mb as f64) * 0.70) as u64)
            .max(DEFAULT_INSTANCE_MAX_RAM_MB as u64);

        let mut used_mb = 0u64;
        let mut running_instances = 0usize;
        for entry in self.instances.iter() {
            let p = entry.value();
            if matches!(
                p.status,
                InstanceStatus::Running
                    | InstanceStatus::Headless
                    | InstanceStatus::Starting
                    | InstanceStatus::Paused
            ) {
                running_instances += 1;
                used_mb = used_mb.saturating_add(p.limits.max_ram_mb as u64);
            }
        }

        let available_mb = budget_mb.saturating_sub(used_mb);
        let max_recommended_instances =
            (budget_mb / (DEFAULT_INSTANCE_MAX_RAM_MB as u64)).max(1) as usize;

        RamBudgetStatus {
            host_total_mb,
            budget_mb,
            used_mb,
            available_mb,
            running_instances,
            max_recommended_instances,
        }
    }

    /// Reap expired leases, stopping and deleting ephemeral instances.
    pub async fn reap_expired_leases(&self) -> usize {
        let now = Utc::now();
        let expired: Vec<LeaseInfo> = self
            .leases
            .iter()
            .filter(|entry| entry.value().expires_at <= now)
            .map(|entry| entry.value().clone())
            .collect();

        let mut cleaned = 0usize;
        for lease in expired {
            if self.leases.remove(&lease.lease_id).is_some() {
                let _ = self.stop_instance(lease.instance_id.as_str()).await;
                if lease.ephemeral {
                    let _ = self.delete_instance(lease.instance_id.as_str()).await;
                }
                cleaned += 1;
            }
        }
        cleaned
    }

    /// Media recording start helper (exposed via JSON-RPC `media.start_recording`).
    pub async fn start_recording(&self, instance: &str, output_path: &Path) -> ZydraResult<()> {
        let id = self.resolve_id(instance)?;
        self.media.start_recording(id.as_str(), output_path)
    }

    /// Media recording stop helper (exposed via JSON-RPC `media.stop_recording`).
    pub async fn stop_recording(&self, instance: &str) -> ZydraResult<PathBuf> {
        let id = self.resolve_id(instance)?;
        self.media.stop_recording(id.as_str())
    }

    pub fn clipboard_get(&self) -> ZydraResult<String> {
        self.media.clipboard_get()
    }

    pub fn clipboard_set(&self, text: &str) -> ZydraResult<()> {
        self.media.clipboard_set(text)
    }

    fn require_worker(&self, id: &InstanceId) -> ZydraResult<Arc<dyn WorkerHandle>> {
        self.workers
            .get(id)
            .map(|w| Arc::clone(w.value()))
            .ok_or_else(|| {
                ZydraError::Runtime(format!("instance '{}' is not running", id))
            })
    }

    fn init_android_rootfs_layout(rootfs_dir: &Path) -> ZydraResult<()> {
        for sub in [
            "data/app",
            "data/data",
            "data/local/tmp",
            "sdcard",
            "system",
        ] {
            std::fs::create_dir_all(rootfs_dir.join(sub))?;
        }
        Ok(())
    }
}

#[async_trait]
impl InstanceController for ZydraDaemon {
    async fn daemon_status(&self) -> ZydraResult<DaemonStatus> {
        let _ = self.reap_expired_leases().await;
        Ok(DaemonStatus {
            version: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
            uptime_secs: self.started_at.elapsed().as_secs(),
            socket_path: self.config.socket_path.clone(),
            api_bind: self.config.api_bind.clone(),
            adb_server_port: self.config.adb_server_port,
            ram_budget: self.compute_ram_budget(),
            total_instances: self.instances.len(),
            active_leases: self.leases.len(),
        })
    }

    async fn ram_budget(&self) -> ZydraResult<RamBudgetStatus> {
        Ok(self.compute_ram_budget())
    }

    async fn create_instance(&self, params: CreateInstanceParams) -> ZydraResult<InstanceProfile> {
        let name = self.validate_unique_name(&params.name)?;
        let id = InstanceId::new();
        let rootfs_dir = self.instance_dir(&id).join("rootfs");
        Self::init_android_rootfs_layout(&rootfs_dir)?;

        let mut profile = InstanceProfile::new(name, rootfs_dir);
        profile.id = id.clone();
        if let Some(identity) = params.identity {
            profile.identity = identity;
        }
        if let Some(network) = params.network {
            profile.network = network;
        }
        if let Some(limits) = params.limits {
            profile.limits = limits;
        }

        self.persist_profile(&profile)?;
        self.instances.insert(id, profile.clone());
        info!(instance_id = %profile.id, name = %profile.name, "created instance");
        Ok(profile)
    }

    async fn list_instances(&self) -> ZydraResult<Vec<InstanceProfile>> {
        let mut list: Vec<InstanceProfile> = self
            .instances
            .iter()
            .map(|entry| entry.value().clone())
            .collect();
        list.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.name.cmp(&b.name)));
        Ok(list)
    }

    async fn get_instance(&self, id_or_name: &str) -> ZydraResult<InstanceProfile> {
        let id = self.resolve_id(id_or_name)?;
        self.instances
            .get(&id)
            .map(|p| p.value().clone())
            .ok_or_else(|| ZydraError::NotFound(format!("instance '{}' not found", id_or_name)))
    }

    async fn delete_instance(&self, id_or_name: &str) -> ZydraResult<()> {
        let id = self.resolve_id(id_or_name)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        // Shut down active worker if still running.
        if let Some((_, worker)) = self.workers.remove(&id) {
            let _ = worker.shutdown().await;
        }
        if let Some((_, profile)) = self.instances.remove(&id) {
            let mut ports = self.ports.lock();
            ports.release_adb(profile.adb_port);
            ports.release_jdwp(profile.jdwp_port);
        }
        self.snapshots.remove(&id);
        self.hooks.remove(&id);

        // Remove any lease pointing to this instance.
        let lease_ids: Vec<String> = self
            .leases
            .iter()
            .filter(|e| e.value().instance_id == id)
            .map(|e| e.key().clone())
            .collect();
        for lid in lease_ids {
            self.leases.remove(&lid);
        }

        let dir = self.instance_dir(&id);
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        info!(instance_id = %id, "deleted instance");
        Ok(())
    }

    async fn clone_instance(&self, params: CloneInstanceParams) -> ZydraResult<InstanceProfile> {
        let new_name = self.validate_unique_name(&params.new_name)?;
        let src_id = self.resolve_id(&params.source)?;
        let _src_lock = self.try_acquire_instance_lock(&src_id)?;

        let src_profile = self
            .instances
            .get(&src_id)
            .map(|p| p.value().clone())
            .ok_or_else(|| ZydraError::NotFound(format!("instance '{}' not found", params.source)))?;

        let new_id = InstanceId::new();
        let new_rootfs = self.instance_dir(&new_id).join("rootfs");
        let apfs_cow = self.storage.clone_dir(&src_profile.rootfs_dir, &new_rootfs)?;
        Self::init_android_rootfs_layout(&new_rootfs)?;

        let rand_hex = &Uuid::new_v4().simple().to_string()[..16];
        let mut identity = src_profile.identity.clone();
        identity.android_id = rand_hex.to_string();
        identity.serial = format!("ZYDRA{}", &rand_hex[..8].to_uppercase());

        let installed_packages = src_profile
            .installed_packages
            .iter()
            .map(|pkg| {
                let mut cloned = pkg.clone();
                if let Ok(rel) = pkg.install_dir.strip_prefix(&src_profile.rootfs_dir) {
                    cloned.install_dir = new_rootfs.join(rel);
                }
                cloned
            })
            .collect();

        let cloned_profile = InstanceProfile {
            id: new_id.clone(),
            name: new_name,
            status: InstanceStatus::Stopped,
            created_at: Utc::now(),
            identity,
            network: src_profile.network.clone(),
            gps: src_profile.gps,
            sensors: src_profile.sensors,
            limits: src_profile.limits,
            installed_packages,
            privileged_mode: src_profile.privileged_mode,
            adb_port: None,
            jdwp_port: None,
            rootfs_dir: new_rootfs,
        };

        self.persist_profile(&cloned_profile)?;
        if let Some(src_hooks) = self.hooks.get(&src_id) {
            let copied = src_hooks.value().clone();
            self.persist_hooks(&new_id, &copied)?;
            self.hooks.insert(new_id.clone(), copied);
        }
        self.instances.insert(new_id.clone(), cloned_profile.clone());

        info!(
            source = %src_id,
            clone = %new_id,
            apfs_cow,
            "cloned instance"
        );
        Ok(cloned_profile)
    }

    async fn start_instance(&self, params: StartInstanceParams) -> ZydraResult<InstanceProfile> {
        let id = self.resolve_id(&params.instance)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        let mut profile = self
            .instances
            .get(&id)
            .map(|p| p.value().clone())
            .ok_or_else(|| {
                ZydraError::NotFound(format!("instance '{}' not found", params.instance))
            })?;

        if matches!(
            profile.status,
            InstanceStatus::Running | InstanceStatus::Headless
        ) && self.workers.contains_key(&id)
        {
            return Ok(profile);
        }

        // Enforce global RAM budget unless force == true.
        if !params.force {
            let budget = self.compute_ram_budget();
            let required = profile.limits.max_ram_mb as u64;
            if budget.used_mb.saturating_add(required) > budget.budget_mb {
                return Err(ZydraError::ResourceExhausted(format!(
                    "starting instance '{}' requires {} MB, but only {} MB / {} MB RAM budget is available (pass force=true to override)",
                    profile.name, required, budget.available_mb, budget.budget_mb
                )));
            }
        }

        // Deterministic ADB & JDWP port allocation.
        let (adb_port, jdwp_port) = {
            let mut ports = self.ports.lock();
            (
                ports.alloc_adb(profile.adb_port),
                ports.alloc_jdwp(profile.jdwp_port),
            )
        };
        profile.adb_port = Some(adb_port);
        profile.jdwp_port = Some(jdwp_port);
        profile.status = InstanceStatus::Starting;

        let worker = match self
            .worker_launcher
            .spawn_worker(&profile, &params.launch_mode)
            .await
        {
            Ok(w) => w,
            Err(err) => {
                let mut ports = self.ports.lock();
                ports.release_adb(Some(adb_port));
                ports.release_jdwp(Some(jdwp_port));
                return Err(err);
            }
        };

        // Re-apply persisted hooks to freshly started worker.
        if let Some(existing_hooks) = self.hooks.get(&id) {
            for hook in existing_hooks.value() {
                let _ = worker
                    .send_command(WorkerCommand::AddHook { hook: hook.clone() })
                    .await;
            }
        }

        profile.status = match params.launch_mode {
            LaunchMode::Headless { .. } => InstanceStatus::Headless,
            LaunchMode::DirectApk { .. } | LaunchMode::MiniLauncher => InstanceStatus::Running,
        };

        self.workers.insert(id.clone(), worker);
        self.persist_profile(&profile)?;
        self.instances.insert(id, profile.clone());

        info!(
            instance_id = %profile.id,
            adb_port,
            jdwp_port,
            status = ?profile.status,
            "started instance"
        );
        Ok(profile)
    }

    async fn stop_instance(&self, id_or_name: &str) -> ZydraResult<()> {
        let id = self.resolve_id(id_or_name)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        if let Some((_, worker)) = self.workers.remove(&id) {
            let _ = worker.shutdown().await;
        }

        if let Some(mut entry) = self.instances.get_mut(&id) {
            let mut ports = self.ports.lock();
            ports.release_adb(entry.adb_port);
            ports.release_jdwp(entry.jdwp_port);
            entry.adb_port = None;
            entry.jdwp_port = None;
            entry.status = InstanceStatus::Stopped;
            self.persist_profile(entry.value())?;
        }
        info!(instance_id = %id, "stopped instance");
        Ok(())
    }

    async fn instance_metrics(&self, id_or_name: &str) -> ZydraResult<InstanceMetrics> {
        let id = self.resolve_id(id_or_name)?;
        if let Some(worker) = self.workers.get(&id) {
            worker.value().metrics().await
        } else {
            Ok(InstanceMetrics::default())
        }
    }

    async fn install_package(&self, params: InstallPackageParams) -> ZydraResult<InstalledPackage> {
        let id = self.resolve_id(&params.instance)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        let meta = self.storage.inspect_apk(&params.apk_path)?;
        let mut profile = self
            .instances
            .get(&id)
            .map(|p| p.value().clone())
            .ok_or_else(|| {
                ZydraError::NotFound(format!("instance '{}' not found", params.instance))
            })?;

        let install_dir = profile.rootfs_dir.join("data/app").join(&meta.package_name);
        std::fs::create_dir_all(&install_dir)?;
        let dest_apk = install_dir.join("base.apk");
        std::fs::copy(&params.apk_path, &dest_apk)?;

        let data_dir = profile.rootfs_dir.join("data/data").join(&meta.package_name);
        std::fs::create_dir_all(&data_dir)?;

        let pkg = InstalledPackage {
            package_name: meta.package_name.clone(),
            label: meta.label,
            version_name: meta.version_name,
            version_code: meta.version_code,
            main_activity: meta.main_activity,
            split_apks: meta.split_apks,
            has_native_arm64: meta.has_native_arm64,
            install_dir,
            size_bytes: meta.size_bytes,
            installed_at: Utc::now(),
        };

        profile
            .installed_packages
            .retain(|existing| existing.package_name != pkg.package_name);
        profile.installed_packages.push(pkg.clone());
        self.persist_profile(&profile)?;
        self.instances.insert(id.clone(), profile);

        if let Some(worker) = self.workers.get(&id) {
            let _ = worker
                .value()
                .send_command(WorkerCommand::InstallApk { apk_path: dest_apk })
                .await;
        }

        debug!(
            instance_id = %id,
            package = %pkg.package_name,
            grant_permissions = params.grant_permissions,
            "installed package"
        );
        Ok(pkg)
    }

    async fn uninstall_package(&self, instance: &str, package: &str) -> ZydraResult<()> {
        let id = self.resolve_id(instance)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        let mut profile = self
            .instances
            .get(&id)
            .map(|p| p.value().clone())
            .ok_or_else(|| ZydraError::NotFound(format!("instance '{}' not found", instance)))?;

        let before = profile.installed_packages.len();
        profile
            .installed_packages
            .retain(|p| p.package_name != package);
        if profile.installed_packages.len() == before {
            return Err(ZydraError::NotFound(format!(
                "package '{}' is not installed on instance '{}'",
                package, profile.name
            )));
        }

        let app_dir = profile.rootfs_dir.join("data/app").join(package);
        if app_dir.exists() {
            let _ = std::fs::remove_dir_all(&app_dir);
        }
        let data_dir = profile.rootfs_dir.join("data/data").join(package);
        if data_dir.exists() {
            let _ = std::fs::remove_dir_all(&data_dir);
        }

        self.persist_profile(&profile)?;
        self.instances.insert(id, profile);
        Ok(())
    }

    async fn list_packages(&self, instance: &str) -> ZydraResult<Vec<InstalledPackage>> {
        let profile = self.get_instance(instance).await?;
        Ok(profile.installed_packages)
    }

    async fn launch_package(
        &self,
        instance: &str,
        package: &str,
        activity: Option<String>,
    ) -> ZydraResult<()> {
        let id = self.resolve_id(instance)?;
        let worker = self.require_worker(&id)?;
        worker
            .send_command(WorkerCommand::Launch {
                mode: LaunchMode::DirectApk {
                    package: package.to_string(),
                    activity,
                },
            })
            .await
    }

    async fn send_input(&self, instance: &str, event: InputEvent) -> ZydraResult<()> {
        let id = self.resolve_id(instance)?;
        let worker = self.require_worker(&id)?;
        worker.send_command(WorkerCommand::SendInput { event }).await
    }

    async fn capture_screen(&self, instance: &str) -> ZydraResult<ScreenCaptureResult> {
        let id = self.resolve_id(instance)?;
        let worker = self.require_worker(&id)?;
        worker.capture_png().await
    }

    async fn surface_info(&self, instance: &str) -> ZydraResult<SurfaceDescriptor> {
        let id = self.resolve_id(instance)?;
        let worker = self.require_worker(&id)?;
        Ok(worker.surface_descriptor())
    }

    async fn dump_ui_tree(&self, instance: &str) -> ZydraResult<UiNode> {
        let id = self.resolve_id(instance)?;
        let worker = self.require_worker(&id)?;
        worker.dump_ui_tree().await
    }

    async fn create_snapshot(&self, instance: &str, name: &str) -> ZydraResult<SnapshotInfo> {
        let id = self.resolve_id(instance)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(ZydraError::Usage("snapshot name must not be empty".into()));
        }

        let profile = self
            .instances
            .get(&id)
            .map(|p| p.value().clone())
            .ok_or_else(|| ZydraError::NotFound(format!("instance '{}' not found", instance)))?;

        let snap_id = format!("snap-{}", &Uuid::new_v4().simple().to_string()[..10]);
        let snap_dir = self.snapshots_dir(&id).join(&snap_id);
        let apfs_cow = self.storage.clone_dir(&profile.rootfs_dir, &snap_dir)?;
        let size_bytes = self.storage.dir_size_bytes(&snap_dir);

        let info = SnapshotInfo {
            id: snap_id,
            instance_id: id.clone(),
            name: trimmed.to_string(),
            created_at: Utc::now(),
            size_bytes,
            apfs_cow,
        };

        let mut snaps = self
            .snapshots
            .get(&id)
            .map(|s| s.value().clone())
            .unwrap_or_default();
        snaps.push(info.clone());
        self.persist_snapshots(&id, &snaps)?;
        self.snapshots.insert(id, snaps);
        Ok(info)
    }

    async fn restore_snapshot(&self, instance: &str, snapshot_id: &str) -> ZydraResult<()> {
        let id = self.resolve_id(instance)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        let profile = self
            .instances
            .get(&id)
            .map(|p| p.value().clone())
            .ok_or_else(|| ZydraError::NotFound(format!("instance '{}' not found", instance)))?;

        let snap = self
            .snapshots
            .get(&id)
            .and_then(|list| {
                list.value()
                    .iter()
                    .find(|s| s.id == snapshot_id || s.name.eq_ignore_ascii_case(snapshot_id))
                    .cloned()
            })
            .ok_or_else(|| {
                ZydraError::NotFound(format!("snapshot '{}' not found", snapshot_id))
            })?;

        let snap_dir = self.snapshots_dir(&id).join(&snap.id);
        if !snap_dir.exists() {
            return Err(ZydraError::NotFound(format!(
                "snapshot data directory '{}' missing",
                snap_dir.display()
            )));
        }

        if profile.rootfs_dir.exists() {
            std::fs::remove_dir_all(&profile.rootfs_dir)?;
        }
        let _ = self.storage.clone_dir(&snap_dir, &profile.rootfs_dir)?;
        Ok(())
    }

    async fn list_snapshots(&self, instance: &str) -> ZydraResult<Vec<SnapshotInfo>> {
        let id = self.resolve_id(instance)?;
        Ok(self
            .snapshots
            .get(&id)
            .map(|s| s.value().clone())
            .unwrap_or_default())
    }

    async fn delete_snapshot(&self, instance: &str, snapshot_id: &str) -> ZydraResult<()> {
        let id = self.resolve_id(instance)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        let mut snaps = self
            .snapshots
            .get(&id)
            .map(|s| s.value().clone())
            .unwrap_or_default();

        let pos = snaps
            .iter()
            .position(|s| s.id == snapshot_id || s.name.eq_ignore_ascii_case(snapshot_id))
            .ok_or_else(|| {
                ZydraError::NotFound(format!("snapshot '{}' not found", snapshot_id))
            })?;
        let removed = snaps.remove(pos);

        let snap_dir = self.snapshots_dir(&id).join(&removed.id);
        if snap_dir.exists() {
            std::fs::remove_dir_all(&snap_dir)?;
        }

        self.persist_snapshots(&id, &snaps)?;
        self.snapshots.insert(id, snaps);
        Ok(())
    }

    async fn acquire_lease(&self, params: LeaseAcquireParams) -> ZydraResult<LeaseInfo> {
        let _ = self.reap_expired_leases().await;

        let holder = params.holder.trim();
        if holder.is_empty() {
            return Err(ZydraError::Usage("lease holder must not be empty".into()));
        }

        let suffix = &Uuid::new_v4().simple().to_string()[..8];
        let lease_id = format!("lease-{}", suffix);
        let safe_holder: String = holder
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(24)
            .collect();
        let ephemeral_name = format!("lease-{}-{}", safe_holder, suffix);

        let profile = if let Some(ref src) = params.source_instance {
            self.clone_instance(CloneInstanceParams {
                source: src.clone(),
                new_name: ephemeral_name,
            })
            .await?
        } else {
            self.create_instance(CreateInstanceParams {
                name: ephemeral_name,
                identity: None,
                network: None,
                limits: None,
            })
            .await?
        };

        let launch_mode = if params.headless {
            LaunchMode::Headless { package: None }
        } else {
            LaunchMode::MiniLauncher
        };

        if let Err(err) = self
            .start_instance(StartInstanceParams {
                instance: profile.id.to_string(),
                launch_mode,
                force: false,
            })
            .await
        {
            // Clean up ephemeral instance if startup fails (e.g. RAM budget exhausted).
            let _ = self.delete_instance(profile.id.as_str()).await;
            return Err(err);
        }

        let created_at = Utc::now();
        let ttl = params.ttl_seconds.unwrap_or(DEFAULT_LEASE_TTL_SECS).max(1);
        let lease = LeaseInfo {
            lease_id: lease_id.clone(),
            instance_id: profile.id,
            holder: holder.to_string(),
            created_at,
            expires_at: created_at + Duration::seconds(ttl as i64),
            ephemeral: true,
        };

        self.leases.insert(lease_id, lease.clone());
        info!(
            lease_id = %lease.lease_id,
            instance_id = %lease.instance_id,
            holder = %lease.holder,
            ttl_secs = ttl,
            "acquired ephemeral lease"
        );
        Ok(lease)
    }

    async fn release_lease(&self, lease_id: &str) -> ZydraResult<()> {
        let (_, lease) = self.leases.remove(lease_id).ok_or_else(|| {
            ZydraError::NotFound(format!("lease '{}' not found", lease_id))
        })?;

        let _ = self.stop_instance(lease.instance_id.as_str()).await;
        if lease.ephemeral {
            let _ = self.delete_instance(lease.instance_id.as_str()).await;
        }
        info!(
            lease_id = %lease.lease_id,
            instance_id = %lease.instance_id,
            ephemeral = lease.ephemeral,
            "released lease"
        );
        Ok(())
    }

    async fn list_leases(&self) -> ZydraResult<Vec<LeaseInfo>> {
        let _ = self.reap_expired_leases().await;
        let mut out: Vec<LeaseInfo> = self
            .leases
            .iter()
            .map(|e| e.value().clone())
            .collect();
        out.sort_by_key(|l| l.created_at);
        Ok(out)
    }

    async fn set_identity(&self, instance: &str, identity: DeviceIdentity) -> ZydraResult<()> {
        let id = self.resolve_id(instance)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        if let Some(mut entry) = self.instances.get_mut(&id) {
            entry.identity = identity;
            self.persist_profile(entry.value())?;
            Ok(())
        } else {
            Err(ZydraError::NotFound(format!(
                "instance '{}' not found",
                instance
            )))
        }
    }

    async fn set_gps(&self, instance: &str, gps: GpsPoint) -> ZydraResult<()> {
        let id = self.resolve_id(instance)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        if let Some(mut entry) = self.instances.get_mut(&id) {
            entry.gps = gps;
            self.persist_profile(entry.value())?;
        } else {
            return Err(ZydraError::NotFound(format!(
                "instance '{}' not found",
                instance
            )));
        }

        if let Some(worker) = self.workers.get(&id) {
            worker
                .value()
                .send_command(WorkerCommand::UpdateGps { gps })
                .await?;
        }
        Ok(())
    }

    async fn set_sensors(&self, instance: &str, sensors: SensorState) -> ZydraResult<()> {
        let id = self.resolve_id(instance)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        if let Some(mut entry) = self.instances.get_mut(&id) {
            entry.sensors = sensors;
            self.persist_profile(entry.value())?;
        } else {
            return Err(ZydraError::NotFound(format!(
                "instance '{}' not found",
                instance
            )));
        }

        if let Some(worker) = self.workers.get(&id) {
            worker
                .value()
                .send_command(WorkerCommand::UpdateSensors { sensors })
                .await?;
        }
        Ok(())
    }

    async fn set_network(&self, instance: &str, network: NetworkProfile) -> ZydraResult<()> {
        let id = self.resolve_id(instance)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        if let Some(mut entry) = self.instances.get_mut(&id) {
            entry.network = network.clone();
            self.persist_profile(entry.value())?;
        } else {
            return Err(ZydraError::NotFound(format!(
                "instance '{}' not found",
                instance
            )));
        }

        if let Some(worker) = self.workers.get(&id) {
            worker
                .value()
                .send_command(WorkerCommand::UpdateNetwork { network })
                .await?;
        }
        Ok(())
    }

    async fn logcat(&self, instance: &str, limit: usize) -> ZydraResult<Vec<LogEntry>> {
        let id = self.resolve_id(instance)?;
        if let Some(worker) = self.workers.get(&id) {
            worker.value().logcat(limit).await
        } else {
            Ok(Vec::new())
        }
    }

    async fn http_traffic(
        &self,
        instance: &str,
        limit: usize,
    ) -> ZydraResult<Vec<HttpTrafficEntry>> {
        let id = self.resolve_id(instance)?;
        if let Some(worker) = self.workers.get(&id) {
            worker.value().http_traffic(limit).await
        } else {
            Ok(Vec::new())
        }
    }

    async fn add_hook(&self, instance: &str, hook: HookSpec) -> ZydraResult<()> {
        let id = self.resolve_id(instance)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        let mut list = self
            .hooks
            .get(&id)
            .map(|h| h.value().clone())
            .unwrap_or_default();
        list.retain(|existing| existing.id != hook.id);
        list.push(hook.clone());
        self.persist_hooks(&id, &list)?;
        self.hooks.insert(id.clone(), list);

        if let Some(worker) = self.workers.get(&id) {
            worker
                .value()
                .send_command(WorkerCommand::AddHook { hook })
                .await?;
        }
        Ok(())
    }

    async fn remove_hook(&self, instance: &str, hook_id: &str) -> ZydraResult<()> {
        let id = self.resolve_id(instance)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        let mut list = self
            .hooks
            .get(&id)
            .map(|h| h.value().clone())
            .unwrap_or_default();
        let before = list.len();
        list.retain(|existing| existing.id != hook_id);
        if list.len() == before {
            return Err(ZydraError::NotFound(format!(
                "hook '{}' not found",
                hook_id
            )));
        }
        self.persist_hooks(&id, &list)?;
        self.hooks.insert(id.clone(), list);

        if let Some(worker) = self.workers.get(&id) {
            worker
                .value()
                .send_command(WorkerCommand::RemoveHook {
                    hook_id: hook_id.to_string(),
                })
                .await?;
        }
        Ok(())
    }

    async fn list_hooks(&self, instance: &str) -> ZydraResult<Vec<HookSpec>> {
        let id = self.resolve_id(instance)?;
        Ok(self
            .hooks
            .get(&id)
            .map(|h| h.value().clone())
            .unwrap_or_default())
    }

    async fn set_privileged(&self, instance: &str, enabled: bool) -> ZydraResult<()> {
        let id = self.resolve_id(instance)?;
        let _lock = self.try_acquire_instance_lock(&id)?;

        if let Some(mut entry) = self.instances.get_mut(&id) {
            entry.privileged_mode = enabled;
            self.persist_profile(entry.value())?;
        } else {
            return Err(ZydraError::NotFound(format!(
                "instance '{}' not found",
                instance
            )));
        }

        if let Some(worker) = self.workers.get(&id) {
            worker
                .value()
                .send_command(WorkerCommand::SetPrivileged { enabled })
                .await?;
        }
        Ok(())
    }
}

/// Helper to build a map of instance IDs to running ADB ports (useful for Wave 2 daemon wiring).
pub fn active_adb_ports(daemon: &ZydraDaemon) -> HashMap<InstanceId, u16> {
    daemon
        .instances
        .iter()
        .filter_map(|e| e.value().adb_port.map(|p| (e.key().clone(), p)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use serde_json::json;
    use tempfile::tempdir;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixStream;
    use tokio::sync::watch;
    use zydra_proto::{methods, HelloParams, HelloResult, JsonRpcRequest, JsonRpcResponse};
    use zydra_types::{HookKind, ResourceLimits};

    #[tokio::test]
    async fn full_crud_clone_start_stop_and_persistence() {
        let dir = tempdir().unwrap();
        let cfg = DaemonConfig::with_home(dir.path());
        let daemon = ZydraDaemon::new(cfg.clone()).unwrap();

        // Create instance
        let p1 = daemon
            .create_instance(CreateInstanceParams {
                name: "Pixel-One".into(),
                identity: None,
                network: None,
                limits: None,
            })
            .await
            .unwrap();
        assert_eq!(p1.status, InstanceStatus::Stopped);
        assert!(dir
            .path()
            .join("instances")
            .join(p1.id.as_str())
            .join("profile.json")
            .exists());

        // Case-insensitive duplicate name rejected
        let dup = daemon
            .create_instance(CreateInstanceParams {
                name: "pixel-one".into(),
                identity: None,
                network: None,
                limits: None,
            })
            .await;
        assert!(matches!(dup, Err(ZydraError::Usage(_))));

        // Write sentinel file inside rootfs, then clone
        let sentinel = p1.rootfs_dir.join("sdcard/hello.txt");
        std::fs::write(&sentinel, b"zydra-clone-test").unwrap();

        let p2 = daemon
            .clone_instance(CloneInstanceParams {
                source: "PIXEL-ONE".into(),
                new_name: "Pixel-Two".into(),
            })
            .await
            .unwrap();
        assert_ne!(p1.id, p2.id);
        assert_ne!(p1.identity.android_id, p2.identity.android_id);
        assert_eq!(
            std::fs::read(p2.rootfs_dir.join("sdcard/hello.txt")).unwrap(),
            b"zydra-clone-test"
        );

        // Start both and check deterministic ADB (5555+) and JDWP (8700+) port allocation
        let started1 = daemon
            .start_instance(StartInstanceParams {
                instance: p1.name.clone(),
                launch_mode: LaunchMode::MiniLauncher,
                force: false,
            })
            .await
            .unwrap();
        assert_eq!(started1.status, InstanceStatus::Running);
        assert_eq!(started1.adb_port, Some(5555));
        assert_eq!(started1.jdwp_port, Some(8700));

        let started2 = daemon
            .start_instance(StartInstanceParams {
                instance: p2.id.to_string(),
                launch_mode: LaunchMode::Headless { package: None },
                force: false,
            })
            .await
            .unwrap();
        assert_eq!(started2.status, InstanceStatus::Headless);
        assert_eq!(started2.adb_port, Some(5556));
        assert_eq!(started2.jdwp_port, Some(8701));

        // Screenshot returns valid PNG magic bytes
        let cap = daemon.capture_screen(p1.id.as_str()).await.unwrap();
        let png = base64::engine::general_purpose::STANDARD
            .decode(&cap.png_base64)
            .unwrap();
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

        // Snapshot create & restore
        let snap = daemon
            .create_snapshot(p1.id.as_str(), "clean-state")
            .await
            .unwrap();
        std::fs::write(&sentinel, b"mutated").unwrap();
        daemon
            .restore_snapshot(p1.id.as_str(), &snap.id)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"zydra-clone-test");

        // Single-writer lock returns Busy on conflict
        {
            let _guard = daemon.try_acquire_instance_lock(&p1.id).unwrap();
            let err = daemon
                .set_privileged(p1.id.as_str(), true)
                .await
                .unwrap_err();
            assert!(matches!(err, ZydraError::Busy(_)));
        }

        // Stop & restart reloads persisted profiles cleanly
        daemon.stop_instance(p1.id.as_str()).await.unwrap();
        daemon.stop_instance(p2.id.as_str()).await.unwrap();

        let reloaded = ZydraDaemon::new(cfg).unwrap();
        let list = reloaded.list_instances().await.unwrap();
        assert_eq!(list.len(), 2);

        reloaded.delete_instance(p2.id.as_str()).await.unwrap();
        assert_eq!(reloaded.list_instances().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn ram_budget_enforcement_and_force_override() {
        let dir = tempdir().unwrap();
        let mut cfg = DaemonConfig::with_home(dir.path());
        cfg.ram_budget_mb = Some(512);
        let daemon = ZydraDaemon::new(cfg).unwrap();

        let a = daemon
            .create_instance(CreateInstanceParams {
                name: "inst-a".into(),
                identity: None,
                network: None,
                limits: Some(ResourceLimits {
                    max_ram_mb: 384,
                    ..ResourceLimits::default()
                }),
            })
            .await
            .unwrap();
        let b = daemon
            .create_instance(CreateInstanceParams {
                name: "inst-b".into(),
                identity: None,
                network: None,
                limits: Some(ResourceLimits {
                    max_ram_mb: 384,
                    ..ResourceLimits::default()
                }),
            })
            .await
            .unwrap();

        daemon
            .start_instance(StartInstanceParams {
                instance: a.id.to_string(),
                launch_mode: LaunchMode::Headless { package: None },
                force: false,
            })
            .await
            .unwrap();

        // Second start exceeds 512 MB budget -> ResourceExhausted
        let rejected = daemon
            .start_instance(StartInstanceParams {
                instance: b.id.to_string(),
                launch_mode: LaunchMode::Headless { package: None },
                force: false,
            })
            .await;
        assert!(matches!(rejected, Err(ZydraError::ResourceExhausted(_))));

        // Override with force: true succeeds
        let forced = daemon
            .start_instance(StartInstanceParams {
                instance: b.id.to_string(),
                launch_mode: LaunchMode::Headless { package: None },
                force: true,
            })
            .await
            .unwrap();
        assert_eq!(forced.status, InstanceStatus::Headless);
    }

    #[tokio::test]
    async fn lease_acquire_and_release_cleans_up_ephemeral_instance() {
        let dir = tempdir().unwrap();
        let daemon = ZydraDaemon::new(DaemonConfig::with_home(dir.path())).unwrap();

        let base = daemon
            .create_instance(CreateInstanceParams {
                name: "golden-base".into(),
                identity: None,
                network: None,
                limits: None,
            })
            .await
            .unwrap();

        let lease = daemon
            .acquire_lease(LeaseAcquireParams {
                holder: "agent-01".into(),
                source_instance: Some(base.name.clone()),
                ttl_seconds: Some(60),
                headless: true,
            })
            .await
            .unwrap();
        assert!(lease.ephemeral);
        assert_ne!(lease.instance_id, base.id);
        assert_eq!(daemon.list_leases().await.unwrap().len(), 1);
        assert_eq!(daemon.list_instances().await.unwrap().len(), 2);

        let leased_profile = daemon.get_instance(lease.instance_id.as_str()).await.unwrap();
        assert_eq!(leased_profile.status, InstanceStatus::Headless);

        // Releasing lease stops and removes the ephemeral instance & directory
        daemon.release_lease(&lease.lease_id).await.unwrap();
        assert!(daemon.list_leases().await.unwrap().is_empty());
        assert_eq!(daemon.list_instances().await.unwrap().len(), 1);
        assert!(daemon.get_instance(lease.instance_id.as_str()).await.is_err());
    }

    #[tokio::test]
    async fn unix_domain_socket_jsonrpc_roundtrip() {
        let dir = tempdir().unwrap();
        let socket_path = dir.path().join("zydrad.sock");
        let mut cfg = DaemonConfig::with_home(dir.path());
        cfg.socket_path = socket_path.clone();

        let daemon = Arc::new(ZydraDaemon::new(cfg).unwrap());
        let (tx, rx) = watch::channel(false);

        let server_daemon = Arc::clone(&daemon);
        let server_sock = socket_path.clone();
        let server_task = tokio::spawn(async move {
            run_unix_socket_server(server_daemon, server_sock, rx)
                .await
                .unwrap();
        });

        // Wait briefly for socket bind
        for _ in 0..50 {
            if socket_path.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        let stream = UnixStream::connect(&socket_path).await.unwrap();
        let (r, mut w) = stream.into_split();
        let mut reader = BufReader::new(r);

        // 1. Hello handshake
        let hello_req = JsonRpcRequest::new(
            1,
            methods::HELLO,
            serde_json::to_value(HelloParams {
                version: "0.1.0".into(),
                client: "test-harness".into(),
            })
            .unwrap(),
        );
        w.write_all(format!("{}\n", serde_json::to_string(&hello_req).unwrap()).as_bytes())
            .await
            .unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let hello_resp: JsonRpcResponse = serde_json::from_str(&line).unwrap();
        assert!(hello_resp.error.is_none());
        let hello: HelloResult = serde_json::from_value(hello_resp.result.unwrap()).unwrap();
        assert_eq!(hello.protocol, zydra_proto::PROTOCOL_VERSION);

        // 2. Create instance via RPC
        let create_req = JsonRpcRequest::new(
            2,
            methods::INSTANCE_CREATE,
            json!({ "name": "rpc-phone" }),
        );
        w.write_all(format!("{}\n", serde_json::to_string(&create_req).unwrap()).as_bytes())
            .await
            .unwrap();
        line.clear();
        reader.read_line(&mut line).await.unwrap();
        let create_resp: JsonRpcResponse = serde_json::from_str(&line).unwrap();
        let created: InstanceProfile = serde_json::from_value(create_resp.result.unwrap()).unwrap();
        assert_eq!(created.name, "rpc-phone");

        // 3. Add hook & list hooks via RPC
        let add_hook_req = JsonRpcRequest::new(
            3,
            methods::DEBUG_ADD_HOOK,
            json!({
                "instance": created.id,
                "hook": HookSpec {
                    id: "h1".into(),
                    class_name: "okhttp3.CertificatePinner".into(),
                    method_name: "check".into(),
                    descriptor: None,
                    hook: HookKind::SslPinningBypass,
                    enabled: true,
                }
            }),
        );
        w.write_all(format!("{}\n", serde_json::to_string(&add_hook_req).unwrap()).as_bytes())
            .await
            .unwrap();
        line.clear();
        reader.read_line(&mut line).await.unwrap();
        let hook_resp: JsonRpcResponse = serde_json::from_str(&line).unwrap();
        assert!(hook_resp.error.is_none());

        // 4. Structured error for missing instance
        let missing_req = JsonRpcRequest::new(
            4,
            methods::INSTANCE_GET,
            json!({ "instance": "does-not-exist" }),
        );
        w.write_all(format!("{}\n", serde_json::to_string(&missing_req).unwrap()).as_bytes())
            .await
            .unwrap();
        line.clear();
        reader.read_line(&mut line).await.unwrap();
        let missing_resp: JsonRpcResponse = serde_json::from_str(&line).unwrap();
        let err = missing_resp.error.unwrap();
        assert_eq!(err.code, -32003);
        assert_eq!(err.data.unwrap().code, "not_found");

        let _ = tx.send(true);
        server_task.await.unwrap();
    }

    #[tokio::test]
    async fn packages_device_props_media_and_lease_reaping() {
        let dir = tempdir().unwrap();
        let daemon = ZydraDaemon::new(DaemonConfig::with_home(dir.path())).unwrap();

        let inst = daemon
            .create_instance(CreateInstanceParams {
                name: "pkg-phone".into(),
                identity: None,
                network: None,
                limits: None,
            })
            .await
            .unwrap();
        daemon
            .start_instance(StartInstanceParams {
                instance: inst.id.to_string(),
                launch_mode: LaunchMode::MiniLauncher,
                force: false,
            })
            .await
            .unwrap();

        // Install, list, launch, and uninstall an APK
        let fake_apk = dir.path().join("com.example.wallet.apk");
        std::fs::write(&fake_apk, b"PK\x03\x04fake-apk-bytes").unwrap();
        let pkg = daemon
            .install_package(InstallPackageParams {
                instance: inst.id.to_string(),
                apk_path: fake_apk,
                grant_permissions: true,
            })
            .await
            .unwrap();
        assert_eq!(pkg.package_name, "com.example.wallet");
        assert_eq!(daemon.list_packages(inst.id.as_str()).await.unwrap().len(), 1);

        daemon
            .launch_package(inst.id.as_str(), &pkg.package_name, None)
            .await
            .unwrap();
        let tree = daemon.dump_ui_tree(inst.id.as_str()).await.unwrap();
        assert_eq!(tree.package, "com.example.wallet");

        let logs = daemon.logcat(inst.id.as_str(), 20).await.unwrap();
        assert!(logs.iter().any(|l| l.tag == "ActivityManager"));

        daemon
            .uninstall_package(inst.id.as_str(), &pkg.package_name)
            .await
            .unwrap();
        assert!(daemon.list_packages(inst.id.as_str()).await.unwrap().is_empty());

        // GPS, sensors, network, clipboard
        let gps = GpsPoint {
            latitude: 35.6762,
            longitude: 139.6503,
            ..GpsPoint::default()
        };
        daemon.set_gps(inst.id.as_str(), gps).await.unwrap();
        let refreshed = daemon.get_instance(inst.id.as_str()).await.unwrap();
        assert!((refreshed.gps.latitude - 35.6762).abs() < 1e-6);

        daemon.clipboard_set("hello-zydra").unwrap();
        assert_eq!(daemon.clipboard_get().unwrap(), "hello-zydra");
    }
}
