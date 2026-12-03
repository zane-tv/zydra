//! Jailed Android 14 Virtual RootFS, virtual `/proc` + `/system/build.prop` synthesis,
//! and macOS APFS Copy-on-Write (`clonefile(2)`) snapshots & instance cloning.

mod cow;
mod virtual_proc;

use chrono::Utc;
use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, RwLock};
use uuid::Uuid;
use zydra_abi::VirtualFs;
use zydra_types::{
    DeviceIdentity, InstanceId, InstanceProfile, SnapshotInfo, ZydraError, ZydraResult,
};

pub use cow::{clone_tree_cow, copy_tree_recursive, dir_logical_size_bytes};
pub use virtual_proc::{
    is_virtual_readonly_path, synthesize_build_prop, synthesize_cpuinfo, synthesize_meminfo,
    synthesize_proc_version, VIRTUAL_PROC_CPUINFO, VIRTUAL_PROC_MEMINFO, VIRTUAL_PROC_VERSION,
    VIRTUAL_SYSTEM_BUILD_PROP,
};

/// Standard Android 14 rootfs directories provisioned inside every jailed instance.
pub const ANDROID_14_BASE_DIRS: &[&str] = &[
    "data/app",
    "data/data",
    "data/local/tmp",
    "sdcard/Download",
    "sdcard/DCIM",
    "system",
    "proc",
];

const MAX_SYMLINK_HOPS: usize = 40;
const SNAPSHOTS_CATALOG_FILE: &str = "snapshots.json";
const DEFAULT_VIRTUAL_RAM_MB: u64 = 4_096;

/// Jailed Android 14 virtual filesystem rooted inside an instance's host `rootfs_dir`.
///
/// Guarantees:
/// - Every Android path is strictly normalized and symlink-checked against `canonical_root`;
///   any attempt to escape via `..`, relative traversal, or absolute/relative symlinks fails
///   with [`ZydraError::Sandbox`].
/// - Virtual files `/proc/cpuinfo`, `/proc/meminfo`, `/proc/version`, and `/system/build.prop`
///   are dynamically synthesized from the instance's live [`DeviceIdentity`].
/// - Snapshots and rootfs clones leverage macOS APFS `clonefile(2)` Copy-on-Write with an
///   automatic cross-volume copy fallback.
pub struct JailedVirtualFs {
    instance_id: InstanceId,
    canonical_root: PathBuf,
    snapshots_dir: PathBuf,
    identity: RwLock<DeviceIdentity>,
    virtual_ram_mb: u64,
    snapshot_lock: Mutex<()>,
}

impl JailedVirtualFs {
    /// Open or initialize a jailed Android 14 virtual rootfs with default [`DeviceIdentity`].
    pub fn new(instance_id: InstanceId, rootfs_dir: PathBuf) -> ZydraResult<Self> {
        Self::open(instance_id, rootfs_dir, DeviceIdentity::default())
    }

    /// Open or initialize a jailed Android 14 virtual rootfs from an [`InstanceProfile`].
    pub fn from_profile(profile: &InstanceProfile) -> ZydraResult<Self> {
        let vfs = Self::open(
            profile.id.clone(),
            profile.rootfs_dir.clone(),
            profile.identity.clone(),
        )?;
        Ok(vfs)
    }

    /// Open or initialize a jailed Android 14 virtual rootfs using a sibling snapshots directory.
    pub fn open(
        instance_id: InstanceId,
        rootfs_dir: PathBuf,
        identity: DeviceIdentity,
    ) -> ZydraResult<Self> {
        let snapshots_dir = default_snapshots_dir(&rootfs_dir);
        Self::open_with_snapshots_dir(instance_id, rootfs_dir, snapshots_dir, identity)
    }

    /// Open or initialize a jailed Android 14 virtual rootfs with an explicit `snapshots_dir`.
    pub fn open_with_snapshots_dir(
        instance_id: InstanceId,
        rootfs_dir: PathBuf,
        snapshots_dir: PathBuf,
        identity: DeviceIdentity,
    ) -> ZydraResult<Self> {
        fs::create_dir_all(&rootfs_dir)?;
        let canonical_root = fs::canonicalize(&rootfs_dir)?;

        // Ensure snapshots_dir is never inside rootfs_dir (which would cause self-cloning recursion).
        if let Some(parent) = snapshots_dir.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        fs::create_dir_all(&snapshots_dir)?;
        let canonical_snapshots = fs::canonicalize(&snapshots_dir)?;
        if canonical_snapshots.starts_with(&canonical_root) {
            return Err(ZydraError::Usage(format!(
                "snapshots_dir ({}) cannot reside inside rootfs_dir ({})",
                canonical_snapshots.display(),
                canonical_root.display()
            )));
        }

        let vfs = Self {
            instance_id,
            canonical_root,
            snapshots_dir: canonical_snapshots,
            identity: RwLock::new(identity),
            virtual_ram_mb: DEFAULT_VIRTUAL_RAM_MB,
            snapshot_lock: Mutex::new(()),
        };
        vfs.init_layout()?;
        Ok(vfs)
    }

    /// Provision the standard Android 14 directory hierarchy and materialize `/system/build.prop`.
    fn init_layout(&self) -> ZydraResult<()> {
        for rel in ANDROID_14_BASE_DIRS {
            fs::create_dir_all(self.canonical_root.join(rel))?;
        }
        self.sync_build_prop_on_disk()?;
        Ok(())
    }

    fn sync_build_prop_on_disk(&self) -> ZydraResult<()> {
        let identity = self.identity();
        let prop_content = synthesize_build_prop(&identity);
        let prop_path = self.canonical_root.join("system/build.prop");
        if let Some(parent) = prop_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(prop_path, prop_content)?;
        Ok(())
    }

    /// Configure the virtual RAM capacity (in MiB) reported by `/proc/meminfo`.
    pub fn with_virtual_ram_mb(mut self, ram_mb: u64) -> Self {
        self.virtual_ram_mb = ram_mb;
        self
    }

    /// Return the owning [`InstanceId`].
    pub fn instance_id(&self) -> &InstanceId {
        &self.instance_id
    }

    /// Return the host directory where CoW snapshots and `snapshots.json` are stored.
    pub fn snapshots_dir(&self) -> &Path {
        &self.snapshots_dir
    }

    /// Return a clone of the current [`DeviceIdentity`].
    pub fn identity(&self) -> DeviceIdentity {
        self.identity
            .read()
            .expect("identity RwLock poisoned")
            .clone()
    }

    /// Update the live [`DeviceIdentity`] and refresh `/system/build.prop` on disk.
    pub fn set_identity(&self, identity: DeviceIdentity) -> ZydraResult<()> {
        {
            let mut guard = self.identity.write().expect("identity RwLock poisoned");
            *guard = identity;
        }
        self.sync_build_prop_on_disk()
    }

    /// List all snapshots recorded in `snapshots.json`, ordered oldest to newest.
    pub fn list_snapshots(&self) -> ZydraResult<Vec<SnapshotInfo>> {
        let _guard = self.snapshot_lock.lock().expect("snapshot mutex poisoned");
        self.read_catalog_unlocked()
    }

    /// Look up a snapshot by `snapshot_id`.
    pub fn get_snapshot(&self, snapshot_id: &str) -> ZydraResult<SnapshotInfo> {
        let _guard = self.snapshot_lock.lock().expect("snapshot mutex poisoned");
        let catalog = self.read_catalog_unlocked()?;
        catalog
            .into_iter()
            .find(|s| s.id == snapshot_id)
            .ok_or_else(|| ZydraError::NotFound(format!("snapshot not found: {snapshot_id}")))
    }

    /// Delete a snapshot by `snapshot_id` (removing both its CoW tree and catalog metadata).
    pub fn delete_snapshot(&self, snapshot_id: &str) -> ZydraResult<()> {
        let _guard = self.snapshot_lock.lock().expect("snapshot mutex poisoned");
        let mut catalog = self.read_catalog_unlocked()?;
        let orig_len = catalog.len();
        catalog.retain(|s| s.id != snapshot_id);
        if catalog.len() == orig_len {
            return Err(ZydraError::NotFound(format!(
                "snapshot not found: {snapshot_id}"
            )));
        }

        let snap_dir = self.snapshot_entry_dir(snapshot_id)?;
        if snap_dir.exists() {
            fs::remove_dir_all(&snap_dir)?;
        }
        self.write_catalog_unlocked(&catalog)?;
        Ok(())
    }

    fn catalog_path(&self) -> PathBuf {
        self.snapshots_dir.join(SNAPSHOTS_CATALOG_FILE)
    }

    fn snapshot_entry_dir(&self, snapshot_id: &str) -> ZydraResult<PathBuf> {
        if snapshot_id.is_empty()
            || snapshot_id.contains('/')
            || snapshot_id.contains('\\')
            || snapshot_id.contains("..")
            || snapshot_id.contains('\0')
        {
            return Err(ZydraError::Sandbox(format!(
                "invalid snapshot id: {snapshot_id}"
            )));
        }
        Ok(self.snapshots_dir.join(snapshot_id))
    }

    fn read_catalog_unlocked(&self) -> ZydraResult<Vec<SnapshotInfo>> {
        let path = self.catalog_path();
        if !path.exists() {
            return Ok(Vec::new());
        }
        let bytes = fs::read(&path)?;
        let list: Vec<SnapshotInfo> = serde_json::from_slice(&bytes)
            .map_err(|e| ZydraError::Format(format!("invalid snapshots.json catalog: {e}")))?;
        Ok(list)
    }

    fn write_catalog_unlocked(&self, catalog: &[SnapshotInfo]) -> ZydraResult<()> {
        fs::create_dir_all(&self.snapshots_dir)?;
        let data = serde_json::to_vec_pretty(catalog)
            .map_err(|e| ZydraError::Internal(format!("failed to serialize snapshots.json: {e}")))?;
        let tmp_path = self
            .snapshots_dir
            .join(format!(".snapshots.{}.tmp", Uuid::new_v4().simple()));
        fs::write(&tmp_path, data)?;
        fs::rename(&tmp_path, self.catalog_path())?;
        Ok(())
    }

    /// Resolve `android_path` into both the canonical jailed host `PathBuf` and its normalized
    /// virtual Android path (e.g. `"/system/build.prop"`).
    fn resolve_both(&self, android_path: &str) -> ZydraResult<(PathBuf, String)> {
        if android_path.contains('\0') {
            return Err(ZydraError::Sandbox(
                "NUL byte rejected in Android path".to_string(),
            ));
        }

        let mut queue: VecDeque<String> = VecDeque::new();
        for seg in android_path.split('/') {
            if !seg.is_empty() {
                queue.push_back(seg.to_string());
            }
        }

        let mut current = self.canonical_root.clone();
        let mut symlink_hops: usize = 0;

        while let Some(seg) = queue.pop_front() {
            if seg == "." {
                continue;
            }
            if seg == ".." {
                if current == self.canonical_root {
                    return Err(ZydraError::Sandbox(format!(
                        "path traversal escapes instance rootfs: {android_path}"
                    )));
                }
                current.pop();
                continue;
            }

            let candidate = current.join(&seg);
            match fs::symlink_metadata(&candidate) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    symlink_hops += 1;
                    if symlink_hops > MAX_SYMLINK_HOPS {
                        return Err(ZydraError::Sandbox(format!(
                            "symlink depth limit exceeded while resolving: {android_path}"
                        )));
                    }

                    let link_target = fs::read_link(&candidate)?;
                    if link_target.is_absolute() {
                        // Absolute symlink targets must stay strictly inside `canonical_root`.
                        let stripped = link_target.strip_prefix(&self.canonical_root).map_err(|_| {
                            ZydraError::Sandbox(format!(
                                "absolute symlink escape rejected: {} -> {}",
                                android_path,
                                link_target.display()
                            ))
                        })?;
                        // Reset resolution to rootfs and prepend target components.
                        current = self.canonical_root.clone();
                        let mut prepend = Vec::new();
                        for comp in stripped.components() {
                            match comp {
                                Component::CurDir => {}
                                Component::ParentDir => prepend.push("..".to_string()),
                                Component::Normal(s) => {
                                    prepend.push(s.to_string_lossy().into_owned())
                                }
                                Component::RootDir | Component::Prefix(_) => {}
                            }
                        }
                        for item in prepend.into_iter().rev() {
                            queue.push_front(item);
                        }
                    } else {
                        // Relative symlink: resolve relative to `current` (`candidate.parent()`).
                        let mut prepend = Vec::new();
                        for comp in link_target.components() {
                            match comp {
                                Component::CurDir => {}
                                Component::ParentDir => prepend.push("..".to_string()),
                                Component::Normal(s) => {
                                    prepend.push(s.to_string_lossy().into_owned())
                                }
                                Component::RootDir | Component::Prefix(_) => {}
                            }
                        }
                        for item in prepend.into_iter().rev() {
                            queue.push_front(item);
                        }
                    }
                }
                Ok(_) => {
                    current = candidate;
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    // Target does not exist yet (e.g. write_file / mkdir_all). Continue walking
                    // remaining components so subsequent `..` escapes are still caught.
                    current = candidate;
                }
                Err(err) => return Err(ZydraError::Io(err)),
            }
        }

        // Defense-in-depth verification that final path is strictly inside `canonical_root`.
        if !current.starts_with(&self.canonical_root) {
            return Err(ZydraError::Sandbox(format!(
                "resolved path escapes rootfs jail: {}",
                current.display()
            )));
        }
        if current.exists() {
            let canonical_final = fs::canonicalize(&current)?;
            if !canonical_final.starts_with(&self.canonical_root) {
                return Err(ZydraError::Sandbox(format!(
                    "canonicalized target escapes rootfs jail: {}",
                    canonical_final.display()
                )));
            }
            current = canonical_final;
        }

        let rel = current
            .strip_prefix(&self.canonical_root)
            .map_err(|_| ZydraError::Sandbox("resolved path outside rootfs".to_string()))?;

        let mut normalized = String::from("/");
        for (idx, comp) in rel.components().enumerate() {
            if idx > 0 {
                normalized.push('/');
            }
            normalized.push_str(&comp.as_os_str().to_string_lossy());
        }

        Ok((current, normalized))
    }
}

impl VirtualFs for JailedVirtualFs {
    fn resolve_android_path(&self, android_path: &str) -> ZydraResult<PathBuf> {
        let (host_path, _) = self.resolve_both(android_path)?;
        Ok(host_path)
    }

    fn read_file(&self, android_path: &str) -> ZydraResult<Vec<u8>> {
        let (host_path, normalized) = self.resolve_both(android_path)?;

        let identity = self.identity();
        if let Some(virtual_bytes) =
            virtual_proc::synthesize_virtual_file(&normalized, &identity, self.virtual_ram_mb)
        {
            return Ok(virtual_bytes);
        }

        match fs::read(&host_path) {
            Ok(bytes) => Ok(bytes),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Err(ZydraError::NotFound(format!(
                    "android file not found: {normalized}"
                )))
            }
            Err(err) => Err(ZydraError::Io(err)),
        }
    }

    fn write_file(&self, android_path: &str, data: &[u8]) -> ZydraResult<()> {
        let (host_path, normalized) = self.resolve_both(android_path)?;

        if is_virtual_readonly_path(&normalized) {
            return Err(ZydraError::Sandbox(format!(
                "cannot modify read-only virtual path: {normalized}"
            )));
        }
        if host_path == self.canonical_root {
            return Err(ZydraError::Sandbox(
                "cannot overwrite rootfs root directory as a file".to_string(),
            ));
        }
        if let Some(parent) = host_path.parent() {
            if !parent.starts_with(&self.canonical_root) {
                return Err(ZydraError::Sandbox(
                    "parent directory escapes rootfs jail".to_string(),
                ));
            }
            fs::create_dir_all(parent)?;
        }
        fs::write(&host_path, data)?;
        Ok(())
    }

    fn list_dir(&self, android_path: &str) -> ZydraResult<Vec<String>> {
        let (host_path, normalized) = self.resolve_both(android_path)?;
        if !host_path.exists() {
            return Err(ZydraError::NotFound(format!(
                "android directory not found: {normalized}"
            )));
        }

        let mut names = BTreeSet::new();
        for entry in fs::read_dir(&host_path)? {
            let entry = entry?;
            names.insert(entry.file_name().to_string_lossy().into_owned());
        }

        // Surface synthesized virtual files alongside on-disk entries.
        if normalized == "/proc" {
            names.insert("cpuinfo".to_string());
            names.insert("meminfo".to_string());
            names.insert("version".to_string());
        } else if normalized == "/system" {
            names.insert("build.prop".to_string());
        }

        Ok(names.into_iter().collect())
    }

    fn mkdir_all(&self, android_path: &str) -> ZydraResult<()> {
        let (host_path, normalized) = self.resolve_both(android_path)?;
        if normalized.starts_with("/proc/") || normalized == "/proc" {
            if normalized == "/proc" {
                return Ok(());
            }
            return Err(ZydraError::Sandbox(format!(
                "cannot create directory inside virtual /proc: {normalized}"
            )));
        }
        fs::create_dir_all(&host_path)?;
        Ok(())
    }

    fn remove(&self, android_path: &str) -> ZydraResult<()> {
        let (host_path, normalized) = self.resolve_both(android_path)?;
        if host_path == self.canonical_root {
            return Err(ZydraError::Sandbox(
                "cannot remove instance rootfs directory".to_string(),
            ));
        }
        if is_virtual_readonly_path(&normalized) {
            return Err(ZydraError::Sandbox(format!(
                "cannot remove read-only virtual path: {normalized}"
            )));
        }

        let meta = match fs::symlink_metadata(&host_path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(ZydraError::NotFound(format!(
                    "android path not found: {normalized}"
                )));
            }
            Err(err) => return Err(ZydraError::Io(err)),
        };

        if meta.file_type().is_dir() {
            fs::remove_dir_all(&host_path)?;
        } else {
            fs::remove_file(&host_path)?;
        }
        Ok(())
    }

    fn root_host_dir(&self) -> &Path {
        &self.canonical_root
    }

    fn snapshot_cow(&self, snapshot_name: &str) -> ZydraResult<SnapshotInfo> {
        if snapshot_name.trim().is_empty() {
            return Err(ZydraError::Usage(
                "snapshot name must not be empty".to_string(),
            ));
        }

        let _guard = self.snapshot_lock.lock().expect("snapshot mutex poisoned");

        let snap_id = format!("snap-{}", &Uuid::new_v4().simple().to_string()[..12]);
        let snap_dir = self.snapshot_entry_dir(&snap_id)?;
        let snap_rootfs = snap_dir.join("rootfs");
        fs::create_dir_all(&snap_dir)?;

        let apfs_cow = match clone_tree_cow(&self.canonical_root, &snap_rootfs) {
            Ok(used_cow) => used_cow,
            Err(err) => {
                let _ = fs::remove_dir_all(&snap_dir);
                return Err(err);
            }
        };

        let size_bytes = dir_logical_size_bytes(&snap_rootfs)?;
        let info = SnapshotInfo {
            id: snap_id,
            instance_id: self.instance_id.clone(),
            name: snapshot_name.to_string(),
            created_at: Utc::now(),
            size_bytes,
            apfs_cow,
        };

        let mut catalog = self.read_catalog_unlocked()?;
        catalog.push(info.clone());
        self.write_catalog_unlocked(&catalog)?;

        Ok(info)
    }

    fn restore_cow(&self, snapshot_id: &str) -> ZydraResult<()> {
        let _guard = self.snapshot_lock.lock().expect("snapshot mutex poisoned");

        let catalog = self.read_catalog_unlocked()?;
        let found = catalog
            .iter()
            .find(|s| s.id == snapshot_id)
            .ok_or_else(|| ZydraError::NotFound(format!("snapshot not found: {snapshot_id}")))?;

        let snap_rootfs = self.snapshot_entry_dir(&found.id)?.join("rootfs");
        if !snap_rootfs.exists() {
            return Err(ZydraError::NotFound(format!(
                "snapshot rootfs payload missing for {}",
                found.id
            )));
        }

        let parent = self.canonical_root.parent().ok_or_else(|| {
            ZydraError::Internal("rootfs directory has no parent directory".to_string())
        })?;
        let token = Uuid::new_v4().simple().to_string();
        let staging = parent.join(format!(".zydra-restore-staging-{token}"));
        let backup = parent.join(format!(".zydra-restore-backup-{token}"));

        // Clone snapshot into sibling staging directory on the same volume for atomic swap.
        if let Err(err) = clone_tree_cow(&snap_rootfs, &staging) {
            let _ = fs::remove_dir_all(&staging);
            return Err(err);
        }

        // Atomically swap live rootfs with restored CoW tree; roll back if rename fails.
        fs::rename(&self.canonical_root, &backup)?;
        if let Err(err) = fs::rename(&staging, &self.canonical_root) {
            let _ = fs::rename(&backup, &self.canonical_root);
            let _ = fs::remove_dir_all(&staging);
            return Err(ZydraError::Io(err));
        }

        let _ = fs::remove_dir_all(&backup);
        Ok(())
    }

    fn clone_rootfs_to(&self, dest_dir: &Path) -> ZydraResult<bool> {
        clone_tree_cow(&self.canonical_root, dest_dir)
    }
}

fn default_snapshots_dir(rootfs_dir: &Path) -> PathBuf {
    let parent = rootfs_dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = rootfs_dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "rootfs".to_string());
    if name == "rootfs" {
        parent.join("snapshots")
    } else {
        parent.join(format!("{name}_snapshots"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use tempfile::TempDir;

    fn make_test_vfs() -> (TempDir, JailedVirtualFs) {
        let tmp = TempDir::new().expect("create tempdir");
        let rootfs = tmp.path().join("rootfs");
        let vfs = JailedVirtualFs::new(InstanceId::from("zyd-test01"), rootfs)
            .expect("init JailedVirtualFs");
        (tmp, vfs)
    }

    #[test]
    fn initializes_android_14_layout() {
        let (_tmp, vfs) = make_test_vfs();
        for dir in ANDROID_14_BASE_DIRS {
            let android_path = format!("/{dir}");
            let host = vfs
                .resolve_android_path(&android_path)
                .expect("resolve base dir");
            assert!(host.is_dir(), "expected base dir {android_path} to exist");
        }

        let proc_entries = vfs.list_dir("/proc").expect("list /proc");
        assert!(proc_entries.contains(&"cpuinfo".to_string()));
        assert!(proc_entries.contains(&"meminfo".to_string()));
        assert!(proc_entries.contains(&"version".to_string()));

        let sys_entries = vfs.list_dir("/system").expect("list /system");
        assert!(sys_entries.contains(&"build.prop".to_string()));
    }

    #[test]
    fn rejects_path_traversal_and_symlink_escape() {
        let (tmp, vfs) = make_test_vfs();

        // Direct relative and rooted parent traversals must fail with ZydraError::Sandbox.
        for malicious in [
            "../../etc/passwd",
            "/../../etc/passwd",
            "/data/../../etc/passwd",
            "/data/local/tmp/../../../../etc/passwd",
            "/data/local/\0evil",
        ] {
            let err = vfs
                .resolve_android_path(malicious)
                .expect_err(&format!("expected traversal rejection for {malicious}"));
            assert!(
                matches!(err, ZydraError::Sandbox(_)),
                "expected ZydraError::Sandbox for {malicious}, got {err:?}"
            );
        }

        // Valid normalized path staying inside the jail succeeds.
        let ok = vfs
            .resolve_android_path("/data/local/../local/./tmp/file.txt")
            .expect("valid normalized path");
        assert!(ok.starts_with(vfs.root_host_dir()));
        assert!(ok.ends_with("data/local/tmp/file.txt"));

        // Absolute symlink escaping to /etc/passwd must be rejected.
        let abs_link = vfs.root_host_dir().join("data/local/tmp/escape_abs");
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/passwd", &abs_link).expect("create abs symlink");
        let err = vfs
            .resolve_android_path("/data/local/tmp/escape_abs")
            .expect_err("absolute symlink escape must fail");
        assert!(matches!(err, ZydraError::Sandbox(_)));

        // Relative symlink escaping above rootfs into host tempdir must be rejected.
        let outside_secret = tmp.path().join("host_secret.txt");
        fs::write(&outside_secret, b"top-secret").expect("write host secret");
        let rel_link = vfs.root_host_dir().join("data/local/tmp/escape_rel");
        #[cfg(unix)]
        std::os::unix::fs::symlink("../../../../host_secret.txt", &rel_link)
            .expect("create rel symlink");
        let err = vfs
            .read_file("/data/local/tmp/escape_rel")
            .expect_err("relative symlink escape must fail");
        assert!(matches!(err, ZydraError::Sandbox(_)));

        // Safe internal relative symlink stays allowed and resolves cleanly.
        vfs.write_file("/data/local/tmp/target.txt", b"safe-content")
            .expect("write target");
        let safe_link = vfs.root_host_dir().join("data/local/tmp/safe_link");
        #[cfg(unix)]
        std::os::unix::fs::symlink("./target.txt", &safe_link).expect("create internal symlink");
        let read_back = vfs
            .read_file("/data/local/tmp/safe_link")
            .expect("read internal symlink");
        assert_eq!(read_back, b"safe-content");

        // Symlink loop is rejected with ZydraError::Sandbox instead of hanging.
        let loop_a = vfs.root_host_dir().join("data/local/tmp/loop_a");
        let loop_b = vfs.root_host_dir().join("data/local/tmp/loop_b");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("./loop_b", &loop_a).expect("create loop_a");
            std::os::unix::fs::symlink("./loop_a", &loop_b).expect("create loop_b");
        }
        let err = vfs
            .resolve_android_path("/data/local/tmp/loop_a")
            .expect_err("symlink loop must fail");
        assert!(matches!(err, ZydraError::Sandbox(_)));

        // mkdir_all and remove stay jailed and refuse removing rootfs.
        vfs.mkdir_all("/data/data/com.zydra.demo/cache")
            .expect("mkdir_all");
        vfs.write_file("/data/data/com.zydra.demo/cache/a.bin", b"123")
            .expect("write inside cache");
        vfs.remove("/data/data/com.zydra.demo")
            .expect("remove directory recursively");
        assert!(matches!(
            vfs.read_file("/data/data/com.zydra.demo/cache/a.bin"),
            Err(ZydraError::NotFound(_))
        ));
        assert!(matches!(vfs.remove("/"), Err(ZydraError::Sandbox(_))));
    }

    #[test]
    fn synthesizes_virtual_proc_and_build_prop_dynamically() {
        let (_tmp, vfs) = make_test_vfs();

        let custom = DeviceIdentity {
            model: "Pixel 8 Pro".to_string(),
            device: "husky".to_string(),
            serial: "ZYDRATEST999".to_string(),
            ..DeviceIdentity::default()
        };
        vfs.set_identity(custom.clone()).expect("set identity");

        let build_prop =
            String::from_utf8(vfs.read_file("/system/build.prop").expect("read build.prop"))
                .expect("utf8");
        assert!(build_prop.contains("ro.product.model=Pixel 8 Pro"));
        assert!(build_prop.contains("ro.product.device=husky"));
        assert!(build_prop.contains("ro.build.version.sdk=34"));
        assert!(build_prop.contains("ro.serialno=ZYDRATEST999"));
        assert!(build_prop.contains(&format!("ro.zydra.android_id={}", custom.android_id)));

        let cpuinfo =
            String::from_utf8(vfs.read_file("/proc/cpuinfo").expect("read cpuinfo")).expect("utf8");
        assert!(cpuinfo.contains("CPU architecture: 8"));
        assert!(cpuinfo.contains("ZYDRATEST999"));

        let meminfo =
            String::from_utf8(vfs.read_file("/proc/meminfo").expect("read meminfo")).expect("utf8");
        assert!(meminfo.contains("MemTotal:"));
        assert!(meminfo.contains("MemAvailable:"));

        let version =
            String::from_utf8(vfs.read_file("/proc/version").expect("read version")).expect("utf8");
        assert!(version.contains("android14"));

        // Virtual read-only files cannot be overwritten.
        let err = vfs
            .write_file("/proc/cpuinfo", b"hacked")
            .expect_err("write to /proc/cpuinfo must fail");
        assert!(matches!(err, ZydraError::Sandbox(_)));
    }

    #[test]
    fn apfs_cow_snapshot_restore_and_clone_isolation_and_speed() {
        let (tmp, vfs) = make_test_vfs();

        // Populate a realistic ~4 MiB payload inside the instance to demonstrate CoW speed.
        let payload_v1 = vec![0xA5u8; 4 * 1024 * 1024];
        vfs.write_file("/data/data/com.example.app/files/state.bin", &payload_v1)
            .expect("write state v1");
        vfs.write_file("/sdcard/Download/note.txt", b"snapshot-v1")
            .expect("write note v1");

        // Snapshot using APFS CoW.
        let t0 = Instant::now();
        let snap = vfs.snapshot_cow("clean-login").expect("snapshot_cow");
        let snap_elapsed = t0.elapsed();

        assert_eq!(snap.name, "clean-login");
        assert!(snap.size_bytes >= payload_v1.len() as u64);
        #[cfg(target_os = "macos")]
        assert!(
            snap.apfs_cow,
            "expected macOS APFS clonefile(2) CoW to be used on local volume"
        );
        assert!(
            snap_elapsed.as_millis() < 250,
            "CoW snapshot unexpectedly slow: {snap_elapsed:?}"
        );

        // Catalog lists the snapshot.
        let list = vfs.list_snapshots().expect("list snapshots");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, snap.id);

        // Mutate live rootfs after snapshot.
        vfs.write_file("/sdcard/Download/note.txt", b"mutated-v2")
            .expect("mutate note");
        vfs.write_file("/data/local/tmp/ephemeral.txt", b"only-in-v2")
            .expect("write ephemeral");

        // Clone mutated rootfs to a new instance directory and verify isolation.
        let cloned_dir = tmp.path().join("cloned_instance/rootfs");
        let t_clone = Instant::now();
        let clone_cow = vfs.clone_rootfs_to(&cloned_dir).expect("clone_rootfs_to");
        let clone_elapsed = t_clone.elapsed();
        #[cfg(target_os = "macos")]
        assert!(clone_cow, "expected APFS CoW for clone_rootfs_to");
        assert!(
            clone_elapsed.as_millis() < 250,
            "CoW clone unexpectedly slow: {clone_elapsed:?}"
        );

        let cloned_vfs = JailedVirtualFs::new(InstanceId::from("zyd-clone02"), cloned_dir)
            .expect("open cloned vfs");
        assert_eq!(
            cloned_vfs
                .read_file("/sdcard/Download/note.txt")
                .expect("read cloned note"),
            b"mutated-v2"
        );
        // Mutating the clone does NOT affect the source instance.
        cloned_vfs
            .write_file("/sdcard/Download/note.txt", b"clone-diverged")
            .expect("write clone");
        assert_eq!(
            vfs.read_file("/sdcard/Download/note.txt")
                .expect("source unchanged"),
            b"mutated-v2"
        );

        // Restore source instance back to snapshot v1.
        let t_restore = Instant::now();
        vfs.restore_cow(&snap.id).expect("restore_cow");
        let restore_elapsed = t_restore.elapsed();
        assert!(
            restore_elapsed.as_millis() < 250,
            "CoW restore unexpectedly slow: {restore_elapsed:?}"
        );

        assert_eq!(
            vfs.read_file("/sdcard/Download/note.txt")
                .expect("restored note"),
            b"snapshot-v1"
        );
        assert!(
            matches!(
                vfs.read_file("/data/local/tmp/ephemeral.txt"),
                Err(ZydraError::NotFound(_))
            ),
            "file created after snapshot must vanish after restore"
        );
        assert_eq!(
            vfs.read_file("/data/data/com.example.app/files/state.bin")
                .expect("restored payload"),
            payload_v1
        );
        // Clone remains completely isolated from source restore.
        assert_eq!(
            cloned_vfs
                .read_file("/sdcard/Download/note.txt")
                .expect("clone isolated"),
            b"clone-diverged"
        );

        // Delete snapshot and confirm catalog is empty.
        vfs.delete_snapshot(&snap.id).expect("delete snapshot");
        assert!(vfs.list_snapshots().expect("list after delete").is_empty());
    }
}
