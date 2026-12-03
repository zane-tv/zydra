//! Clean-room `android.content.SharedPreferences` persisted as JSON inside [`VirtualFs`].

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use zydra_abi::VirtualFs;
use zydra_types::{ZydraError, ZydraResult};

/// Typed preference values supported by Android's `SharedPreferences`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum PrefValue {
    String(String),
    Int(i32),
    Long(i64),
    Float(f32),
    Bool(bool),
    StringSet(Vec<String>),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedPrefs {
    version: u32,
    entries: BTreeMap<String, PrefValue>,
}

fn validate_segment(label: &str, segment: &str) -> ZydraResult<()> {
    if segment.is_empty()
        || segment.contains('/')
        || segment.contains('\\')
        || segment.contains("..")
        || segment.contains('\0')
    {
        return Err(ZydraError::Sandbox(format!(
            "invalid {label} segment for SharedPreferences: {segment:?}"
        )));
    }
    Ok(())
}

/// JSON-backed `SharedPreferences` persisted at `/data/data/<pkg>/shared_prefs/<name>.json`.
pub struct SharedPreferences {
    vfs: Arc<dyn VirtualFs>,
    package_name: String,
    name: String,
    dir_path: String,
    file_path: String,
    entries: RwLock<BTreeMap<String, PrefValue>>,
}

impl SharedPreferences {
    /// Opens or creates a `SharedPreferences` store inside the jailed [`VirtualFs`].
    pub fn open(
        vfs: Arc<dyn VirtualFs>,
        package_name: impl Into<String>,
        name: impl Into<String>,
    ) -> ZydraResult<Self> {
        let package_name = package_name.into();
        let name = name.into();
        validate_segment("package_name", &package_name)?;
        validate_segment("prefs_name", &name)?;

        let dir_path = format!("/data/data/{package_name}/shared_prefs");
        let file_path = format!("{dir_path}/{name}.json");

        let prefs = Self {
            vfs,
            package_name,
            name,
            dir_path,
            file_path,
            entries: RwLock::new(BTreeMap::new()),
        };
        prefs.reload()?;
        Ok(prefs)
    }

    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn android_path(&self) -> &str {
        &self.file_path
    }

    /// Reloads preference values from [`VirtualFs`]. Missing files initialize an empty map.
    pub fn reload(&self) -> ZydraResult<()> {
        match self.vfs.read_file(&self.file_path) {
            Ok(bytes) => {
                if bytes.is_empty() {
                    self.entries.write().clear();
                    return Ok(());
                }
                let persisted: PersistedPrefs = serde_json::from_slice(&bytes).map_err(|e| {
                    ZydraError::Format(format!(
                        "corrupt SharedPreferences JSON at {}: {e}",
                        self.file_path
                    ))
                })?;
                *self.entries.write() = persisted.entries;
                Ok(())
            }
            Err(ZydraError::NotFound(_)) => {
                self.entries.write().clear();
                Ok(())
            }
            Err(ZydraError::Io(ref io_err)) if io_err.kind() == std::io::ErrorKind::NotFound => {
                self.entries.write().clear();
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    fn persist(&self, map: &BTreeMap<String, PrefValue>) -> ZydraResult<()> {
        self.vfs.mkdir_all(&self.dir_path)?;
        let payload = PersistedPrefs {
            version: 1,
            entries: map.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&payload)
            .map_err(|e| ZydraError::Internal(format!("serialize SharedPreferences failed: {e}")))?;
        self.vfs.write_file(&self.file_path, &bytes)
    }

    pub fn edit(&self) -> SharedPreferencesEditor<'_> {
        SharedPreferencesEditor {
            prefs: self,
            clear_all: false,
            removals: Vec::new(),
            updates: BTreeMap::new(),
        }
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entries.read().contains_key(key)
    }

    pub fn get_all(&self) -> BTreeMap<String, PrefValue> {
        self.entries.read().clone()
    }

    pub fn get_string(&self, key: &str, default: Option<&str>) -> Option<String> {
        match self.entries.read().get(key) {
            Some(PrefValue::String(s)) => Some(s.clone()),
            _ => default.map(ToOwned::to_owned),
        }
    }

    pub fn get_int(&self, key: &str, default: i32) -> i32 {
        match self.entries.read().get(key) {
            Some(PrefValue::Int(v)) => *v,
            _ => default,
        }
    }

    pub fn get_long(&self, key: &str, default: i64) -> i64 {
        match self.entries.read().get(key) {
            Some(PrefValue::Long(v)) => *v,
            _ => default,
        }
    }

    pub fn get_float(&self, key: &str, default: f32) -> f32 {
        match self.entries.read().get(key) {
            Some(PrefValue::Float(v)) => *v,
            _ => default,
        }
    }

    pub fn get_bool(&self, key: &str, default: bool) -> bool {
        match self.entries.read().get(key) {
            Some(PrefValue::Bool(v)) => *v,
            _ => default,
        }
    }

    pub fn get_string_set(&self, key: &str) -> Option<Vec<String>> {
        match self.entries.read().get(key) {
            Some(PrefValue::StringSet(set)) => Some(set.clone()),
            _ => None,
        }
    }
}

/// Transactional editor modeled after `SharedPreferences.Editor`.
pub struct SharedPreferencesEditor<'a> {
    prefs: &'a SharedPreferences,
    clear_all: bool,
    removals: Vec<String>,
    updates: BTreeMap<String, PrefValue>,
}

impl<'a> SharedPreferencesEditor<'a> {
    pub fn put_string(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.updates
            .insert(key.into(), PrefValue::String(value.into()));
        self
    }

    pub fn put_int(mut self, key: impl Into<String>, value: i32) -> Self {
        self.updates.insert(key.into(), PrefValue::Int(value));
        self
    }

    pub fn put_long(mut self, key: impl Into<String>, value: i64) -> Self {
        self.updates.insert(key.into(), PrefValue::Long(value));
        self
    }

    pub fn put_float(mut self, key: impl Into<String>, value: f32) -> Self {
        self.updates.insert(key.into(), PrefValue::Float(value));
        self
    }

    pub fn put_bool(mut self, key: impl Into<String>, value: bool) -> Self {
        self.updates.insert(key.into(), PrefValue::Bool(value));
        self
    }

    pub fn put_string_set(mut self, key: impl Into<String>, values: Vec<String>) -> Self {
        self.updates
            .insert(key.into(), PrefValue::StringSet(values));
        self
    }

    pub fn remove(mut self, key: impl Into<String>) -> Self {
        let key = key.into();
        self.updates.remove(&key);
        self.removals.push(key);
        self
    }

    pub fn clear(mut self) -> Self {
        self.clear_all = true;
        self.removals.clear();
        self.updates.clear();
        self
    }

    /// Atomically applies staged edits in memory and flushes them as JSON to [`VirtualFs`].
    pub fn commit(self) -> ZydraResult<()> {
        let mut guard = self.prefs.entries.write();
        if self.clear_all {
            guard.clear();
        }
        for key in self.removals {
            guard.remove(&key);
        }
        for (key, value) in self.updates {
            guard.insert(key, value);
        }
        self.prefs.persist(&guard)
    }

    /// Alias for [`Self::commit`] matching Android's `Editor.apply()`.
    pub fn apply(self) -> ZydraResult<()> {
        self.commit()
    }
}
