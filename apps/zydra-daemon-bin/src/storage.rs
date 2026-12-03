//! Wave-2 `StorageOps` backed by `zydra-vfs` (APFS CoW `clonefile(2)` + Android 14 rootfs),
//! `zydra-apk` (`.apk`/`.apks`/`.xapk`/`.apkm` + strict `arm64-v8a` inspection), and
//! `zydra-sandbox` (`host_total_ram_mb()`).

use std::path::Path;
use zydra_abi::VirtualFs;
use zydra_apk::ApkBundle;
use zydra_daemon::{ApkMetadata, StorageOps};
use zydra_sandbox::host_total_ram_mb;
use zydra_types::{InstanceId, InstanceProfile, ZydraError, ZydraResult};
use zydra_vfs::{clone_tree_cow, dir_logical_size_bytes, JailedVirtualFs, ANDROID_14_BASE_DIRS};

/// Production `StorageOps` implementation wired into `zydrad`.
#[derive(Debug, Default)]
pub struct RealStorageOps {
    host_ram_override_mb: Option<u64>,
}

impl RealStorageOps {
    pub fn new() -> Self {
        Self {
            host_ram_override_mb: None,
        }
    }

    #[cfg(test)]
    pub fn with_host_ram_mb(host_ram_mb: u64) -> Self {
        Self {
            host_ram_override_mb: Some(host_ram_mb),
        }
    }

    /// Initialize an instance's jailed Android 14 rootfs layout and `/system/build.prop` via
    /// [`JailedVirtualFs::from_profile`].
    pub fn ensure_instance_rootfs(profile: &InstanceProfile) -> ZydraResult<JailedVirtualFs> {
        JailedVirtualFs::from_profile(profile)
    }
}

impl StorageOps for RealStorageOps {
    fn clone_dir(&self, src: &Path, dst: &Path) -> ZydraResult<bool> {
        if !src.exists() {
            let vfs = JailedVirtualFs::new(InstanceId::new(), dst.to_path_buf())?;
            let _ = vfs.root_host_dir();
            return Ok(false);
        }

        // If `src` is an instance `rootfs/` directory with a sibling `profile.json`, open it
        // through `JailedVirtualFs::from_profile` so Android 14 dirs and `/system/build.prop`
        // are guaranteed intact prior to APFS CoW `clonefile(2)`.
        let is_rootfs_dir = src
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "rootfs");

        if is_rootfs_dir {
            if let Some(instance_dir) = src.parent() {
                let profile_path = instance_dir.join("profile.json");
                if profile_path.is_file() {
                    if let Ok(raw) = std::fs::read(&profile_path) {
                        if let Ok(mut profile) = serde_json::from_slice::<InstanceProfile>(&raw) {
                            profile.rootfs_dir = src.to_path_buf();
                            let vfs = JailedVirtualFs::from_profile(&profile)?;
                            return vfs.clone_rootfs_to(dst);
                        }
                    }
                }
            }
        }

        // Snapshot restore or standalone tree clone: preserve source untouched via APFS CoW.
        let used_cow = clone_tree_cow(src, dst)?;

        if dst
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "rootfs")
        {
            for rel in ANDROID_14_BASE_DIRS {
                std::fs::create_dir_all(dst.join(rel))?;
            }
        }

        Ok(used_cow)
    }

    fn inspect_apk(&self, apk_path: &Path) -> ZydraResult<ApkMetadata> {
        let meta = std::fs::metadata(apk_path).map_err(|err| {
            ZydraError::NotFound(format!(
                "apk '{}' not readable: {}",
                apk_path.display(),
                err
            ))
        })?;
        if !meta.is_file() {
            return Err(ZydraError::Format(format!(
                "apk path '{}' is not a regular file",
                apk_path.display()
            )));
        }

        // Real `.apk`, `.apks`, `.xapk`, `.apkm` parsing + strict Apple Silicon `arm64-v8a` check.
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
        self.host_ram_override_mb.unwrap_or_else(host_total_ram_mb)
    }

    fn dir_size_bytes(&self, path: &Path) -> u64 {
        dir_logical_size_bytes(path).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use zydra_apk::{
        build_minimal_test_apk, build_test_apk, build_test_apks, build_test_split_apk, TestApkSpec,
    };

    struct TempGuard(PathBuf);

    impl TempGuard {
        fn new(tag: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "zydrad-storage-test-{}-{}-{}",
                std::process::id(),
                tag,
                n
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn real_storage_ops_apfs_cow_clone_and_apk_metadata_extraction() {
        let tmp = TempGuard::new("cow-apk");
        let ops = RealStorageOps::new();

        // 1. Real host RAM detection via zydra-sandbox.
        assert!(ops.host_total_ram_mb() >= 1024);

        // 2. Real APK metadata extraction via zydra-apk::ApkBundle::load_arm64.
        let apk_bytes = build_minimal_test_apk(
            "com.zydra.wallet",
            "Zydra Wallet",
            ".ui.WalletActivity",
            None,
        )
        .unwrap();
        let apk_path = tmp.path().join("wallet.apk");
        std::fs::write(&apk_path, &apk_bytes).unwrap();

        let meta = ops.inspect_apk(&apk_path).unwrap();
        assert_eq!(meta.package_name, "com.zydra.wallet");
        assert_eq!(meta.label, "Zydra Wallet");
        assert_eq!(meta.version_name, "1.0.0");
        assert_eq!(meta.version_code, 1);
        assert_eq!(
            meta.main_activity.as_deref(),
            Some("com.zydra.wallet.ui.WalletActivity")
        );
        assert!(!meta.has_native_arm64);
        assert_eq!(meta.size_bytes, apk_bytes.len() as u64);

        // 3. Split `.apks` with arm64-v8a native library.
        let split = build_test_split_apk(
            "com.zydra.wallet",
            "config.arm64_v8a",
            &[("arm64-v8a", "libcrypto.so", b"\x7fELFarm64")],
            &[],
        )
        .unwrap();
        let apks_bytes = build_test_apks(&apk_bytes, &[("base-arm64_v8a.apk", &split)]).unwrap();
        let apks_path = tmp.path().join("wallet.apks");
        std::fs::write(&apks_path, &apks_bytes).unwrap();

        let split_meta = ops.inspect_apk(&apks_path).unwrap();
        assert_eq!(split_meta.package_name, "com.zydra.wallet");
        assert!(split_meta.has_native_arm64);
        assert_eq!(split_meta.split_apks, vec!["splits/base-arm64_v8a.apk"]);

        // 4. Legacy ARM32-only APK rejected cleanly.
        let mut arm32_spec = TestApkSpec::minimal("com.legacy.app", "Legacy", ".Main");
        arm32_spec.native_libs = vec![(
            "armeabi-v7a".into(),
            "libold.so".into(),
            b"\x7fELF32".to_vec(),
        )];
        let arm32_path = tmp.path().join("legacy32.apk");
        std::fs::write(&arm32_path, build_test_apk(&arm32_spec).unwrap()).unwrap();
        let err = ops.inspect_apk(&arm32_path).unwrap_err();
        assert!(matches!(err, ZydraError::Format(_)));

        // 5. Real APFS CoW clone of an instance rootfs with Android 14 layout + isolation.
        let inst_a = tmp.path().join("instances/inst-a");
        let rootfs_a = inst_a.join("rootfs");
        std::fs::create_dir_all(&rootfs_a).unwrap();
        let profile_a = InstanceProfile::new("inst-a", rootfs_a.clone());
        std::fs::write(
            inst_a.join("profile.json"),
            serde_json::to_vec_pretty(&profile_a).unwrap(),
        )
        .unwrap();
        let vfs_a = RealStorageOps::ensure_instance_rootfs(&profile_a).unwrap();
        let blob = vec![0x77u8; 512 * 1024];
        vfs_a
            .write_file("/data/data/com.zydra.wallet/files/ledger.bin", &blob)
            .unwrap();

        let rootfs_b = tmp.path().join("instances/inst-b/rootfs");
        let used_cow = ops.clone_dir(&rootfs_a, &rootfs_b).unwrap();
        #[cfg(target_os = "macos")]
        assert!(
            used_cow,
            "expected macOS APFS clonefile(2) CoW to be used on local volume"
        );
        let _ = used_cow;

        // Verify cloned data + Android 14 build.prop + write isolation.
        let cloned_blob_path = rootfs_b.join("data/data/com.zydra.wallet/files/ledger.bin");
        assert_eq!(std::fs::read(&cloned_blob_path).unwrap().len(), blob.len());
        assert!(rootfs_b.join("system/build.prop").is_file());
        assert!(ops.dir_size_bytes(&rootfs_b) >= blob.len() as u64);

        // Mutating clone must not mutate source.
        std::fs::write(&cloned_blob_path, b"mutated").unwrap();
        assert_eq!(
            vfs_a
                .read_file("/data/data/com.zydra.wallet/files/ledger.bin")
                .unwrap()
                .len(),
            blob.len()
        );
    }

    #[test]
    fn custom_host_ram_override_works() {
        let ops = RealStorageOps::with_host_ram_mb(24_576);
        assert_eq!(ops.host_total_ram_mb(), 24_576);
    }
}
