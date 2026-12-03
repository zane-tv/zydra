//! Android 14 `SystemProperties` backed by [`DeviceIdentity`] and `BinderLite` local IPC registry.

use crate::bundle::Bundle;
use parking_lot::RwLock;
use std::collections::BTreeMap;
use std::sync::Arc;
use zydra_types::{DeviceIdentity, ZydraError, ZydraResult};

/// Clean-room Android 14 (`API 34`) system properties store backed by [`DeviceIdentity`].
pub struct SystemProperties {
    props: RwLock<BTreeMap<String, String>>,
}

impl Default for SystemProperties {
    fn default() -> Self {
        Self::from_identity(&DeviceIdentity::default())
    }
}

impl SystemProperties {
    /// Populate canonical Android 14 (`API 34`) system properties from a [`DeviceIdentity`].
    pub fn from_identity(identity: &DeviceIdentity) -> Self {
        let store = Self {
            props: RwLock::new(BTreeMap::new()),
        };
        store.apply_identity(identity);
        store
    }

    /// Synchronize properties when a device's [`DeviceIdentity`] changes.
    pub fn apply_identity(&self, identity: &DeviceIdentity) {
        let mut map = self.props.write();
        map.insert("ro.product.model".into(), identity.model.clone());
        map.insert("ro.product.manufacturer".into(), identity.manufacturer.clone());
        map.insert("ro.product.brand".into(), identity.brand.clone());
        map.insert("ro.product.device".into(), identity.device.clone());
        map.insert("ro.product.name".into(), identity.product.clone());
        map.insert("ro.product.board".into(), identity.device.clone());
        map.insert("ro.build.fingerprint".into(), identity.fingerprint.clone());
        map.insert("ro.build.id".into(), identity.build_id.clone());
        map.insert("ro.build.display.id".into(), identity.build_id.clone());
        map.insert("ro.build.version.sdk".into(), identity.sdk_int.to_string());
        map.insert("ro.build.version.release".into(), identity.release.clone());
        map.insert("ro.build.version.codename".into(), "REL".into());
        map.insert("ro.build.version.security_patch".into(), "2024-09-05".into());
        map.insert("ro.build.tags".into(), "release-keys".into());
        map.insert("ro.build.type".into(), "user".into());
        map.insert("ro.serialno".into(), identity.serial.clone());
        map.insert("ro.boot.serialno".into(), identity.serial.clone());
        map.insert("ro.product.cpu.abi".into(), identity.abi.clone());
        map.insert("ro.product.cpu.abilist".into(), identity.abi.clone());
        map.insert("ro.product.cpu.abilist64".into(), identity.abi.clone());
        map.insert("ro.product.cpu.abilist32".into(), String::new());
        map.insert("ro.product.locale".into(), identity.locale.clone());
        map.insert("persist.sys.locale".into(), identity.locale.clone());
        map.insert("persist.sys.timezone".into(), identity.timezone.clone());
        map.insert("ro.sf.lcd_density".into(), identity.density_dpi.to_string());
        map.insert("ro.hardware".into(), "zydra".into());
        map.insert("ro.kernel.qemu".into(), "0".into());
        map.insert("sys.boot_completed".into(), "1".into());
        map.insert("sys.zydra.android_id".into(), identity.android_id.clone());
        map.insert(
            "sys.zydra.screen".into(),
            format!("{}x{}", identity.screen_width, identity.screen_height),
        );
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.props.read().get(key).cloned()
    }

    pub fn get_or(&self, key: &str, default: &str) -> String {
        self.get(key).unwrap_or_else(|| default.to_string())
    }

    pub fn get_i32(&self, key: &str, default: i32) -> i32 {
        self.get(key)
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(default)
    }

    pub fn get_bool(&self, key: &str, default: bool) -> bool {
        match self.get(key).as_deref() {
            Some("1" | "true" | "y" | "yes" | "on") => true,
            Some("0" | "false" | "n" | "no" | "off") => false,
            _ => default,
        }
    }

    /// Set a mutable property. Rejects attempts to mutate read-only `ro.*` keys.
    pub fn set(&self, key: impl Into<String>, value: impl Into<String>) -> ZydraResult<()> {
        let key = key.into();
        if key.starts_with("ro.") {
            return Err(ZydraError::Sandbox(format!(
                "cannot modify read-only system property '{key}'"
            )));
        }
        self.props.write().insert(key, value.into());
        Ok(())
    }

    /// Privileged/spoofing override allowing modification of any property including `ro.*`.
    pub fn set_override(&self, key: impl Into<String>, value: impl Into<String>) {
        self.props.write().insert(key.into(), value.into());
    }

    pub fn all(&self) -> BTreeMap<String, String> {
        self.props.read().clone()
    }

    /// Format properties in standard Android `getprop` output format (`[key]: [value]`).
    pub fn format_getprop(&self) -> String {
        let guard = self.props.read();
        let mut out = String::new();
        for (k, v) in guard.iter() {
            out.push_str(&format!("[{k}]: [{v}]\n"));
        }
        out
    }
}

/// Trait implemented by local IPC services registered in [`BinderLite`].
pub trait BinderService: Send + Sync {
    /// Interface descriptor (e.g. `"android.app.IActivityManager"`).
    fn interface_descriptor(&self) -> &str;

    /// Handle a synchronous transaction identified by `code` with typed [`Bundle`] payload.
    fn transact(&self, code: u32, data: &Bundle) -> ZydraResult<Bundle>;
}

/// Lightweight in-process `ServiceManager` / Binder IPC registry.
#[derive(Default)]
pub struct BinderLite {
    services: RwLock<BTreeMap<String, Arc<dyn BinderService>>>,
}

impl BinderLite {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_service(&self, name: impl Into<String>, service: Arc<dyn BinderService>) {
        self.services.write().insert(name.into(), service);
    }

    pub fn remove_service(&self, name: &str) -> bool {
        self.services.write().remove(name).is_some()
    }

    pub fn get_service(&self, name: &str) -> Option<Arc<dyn BinderService>> {
        self.services.read().get(name).cloned()
    }

    pub fn check_service(&self, name: &str) -> bool {
        self.services.read().contains_key(name)
    }

    pub fn list_services(&self) -> Vec<String> {
        self.services.read().keys().cloned().collect()
    }

    /// Dispatch a Binder transaction to the named service.
    pub fn transact(&self, service_name: &str, code: u32, data: &Bundle) -> ZydraResult<Bundle> {
        let svc = self.get_service(service_name).ok_or_else(|| {
            ZydraError::NotFound(format!("binder service '{service_name}' not registered"))
        })?;
        svc.transact(code, data)
    }
}
