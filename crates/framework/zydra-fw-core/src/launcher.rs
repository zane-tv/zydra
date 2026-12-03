//! Lightweight built-in Mini-Launcher state helper for `LaunchMode::MiniLauncher`.

use crate::activity::ActivityStack;
use crate::intent::{ComponentName, Intent, FLAG_ACTIVITY_CLEAR_TASK, FLAG_ACTIVITY_NEW_TASK};
use crate::package::PackageRegistry;
use serde::{Deserialize, Serialize};
use zydra_types::{ColorRgba, InstalledPackage, LaunchMode, ZydraError, ZydraResult};

pub const MINI_LAUNCHER_PACKAGE: &str = "dev.zydra.minilauncher";
pub const MINI_LAUNCHER_ACTIVITY: &str = "dev.zydra.minilauncher.LauncherActivity";

/// Curated Material 3 inspired icon surface accents for deterministic app tile generation.
const LAUNCHER_ACCENTS: [u32; 8] = [
    0xFF_3B_82_F6, // cobalt blue
    0xFF_10_B9_81, // emerald
    0xFF_F5_9E_0B, // amber
    0xFF_EC_48_99, // rose
    0xFF_8B_5C_F6, // violet
    0xFF_06_B6_D4, // cyan
    0xFF_EF_44_44, // coral red
    0xFF_63_66_F1, // indigo
];

/// Launcher tile metadata for an installed application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LauncherAppEntry {
    pub package_name: String,
    pub label: String,
    pub main_activity: String,
    pub version_name: String,
    pub icon_color: ColorRgba,
    pub monogram: String,
}

impl LauncherAppEntry {
    pub fn from_installed(pkg: &InstalledPackage) -> Option<Self> {
        let main_activity = pkg.main_activity.clone()?;
        let label = if pkg.label.trim().is_empty() {
            pkg.package_name.clone()
        } else {
            pkg.label.clone()
        };
        let monogram = derive_monogram(&label);
        let icon_color = derive_accent_color(&pkg.package_name);
        Some(Self {
            package_name: pkg.package_name.clone(),
            label,
            main_activity,
            version_name: pkg.version_name.clone(),
            icon_color,
            monogram,
        })
    }
}

fn derive_monogram(label: &str) -> String {
    let mut words = label.split_whitespace().filter(|w| !w.is_empty());
    match (words.next(), words.next()) {
        (Some(first), Some(second)) => {
            let c1 = first.chars().next().unwrap_or('A');
            let c2 = second.chars().next().unwrap_or(' ');
            format!("{}{}", c1.to_ascii_uppercase(), c2.to_ascii_uppercase())
        }
        (Some(first), None) => first
            .chars()
            .take(2)
            .map(|c| c.to_ascii_uppercase())
            .collect(),
        _ => "AP".to_string(),
    }
}

fn derive_accent_color(package_name: &str) -> ColorRgba {
    let mut hash: u32 = 2166136261;
    for byte in package_name.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16777619);
    }
    let argb = LAUNCHER_ACCENTS[(hash as usize) % LAUNCHER_ACCENTS.len()];
    ColorRgba::from_argb(argb)
}

/// Result of bootstrapping an instance according to [`LaunchMode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchBootstrapResult {
    MiniLauncher {
        activity_id: u64,
        app_count: usize,
    },
    DirectApp {
        activity_id: u64,
        component: ComponentName,
    },
    HeadlessIdle,
}

/// State helper driving Zydra's built-in Mini-Launcher when booting in `LaunchMode::MiniLauncher`.
#[derive(Debug, Clone, Default)]
pub struct MiniLauncherState {
    apps: Vec<LauncherAppEntry>,
    search_query: String,
    selected_index: Option<usize>,
}

impl MiniLauncherState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_registry(registry: &PackageRegistry) -> Self {
        let mut state = Self::new();
        state.refresh(registry);
        state
    }

    pub fn launcher_component() -> ComponentName {
        ComponentName::new(MINI_LAUNCHER_PACKAGE, MINI_LAUNCHER_ACTIVITY)
    }

    pub fn launcher_intent() -> Intent {
        Intent::main_launcher(MINI_LAUNCHER_PACKAGE, MINI_LAUNCHER_ACTIVITY)
            .add_flags(FLAG_ACTIVITY_NEW_TASK | FLAG_ACTIVITY_CLEAR_TASK)
    }

    pub fn refresh(&mut self, registry: &PackageRegistry) {
        self.apps = registry
            .launcher_packages()
            .iter()
            .filter_map(LauncherAppEntry::from_installed)
            .collect();
        if let Some(idx) = self.selected_index {
            if idx >= self.apps.len() {
                self.selected_index = None;
            }
        }
    }

    pub fn apps(&self) -> &[LauncherAppEntry] {
        &self.apps
    }

    pub fn search_query(&self) -> &str {
        &self.search_query
    }

    pub fn set_search_query(&mut self, query: impl Into<String>) {
        self.search_query = query.into();
    }

    pub fn filtered_apps(&self) -> Vec<&LauncherAppEntry> {
        let needle = self.search_query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return self.apps.iter().collect();
        }
        self.apps
            .iter()
            .filter(|app| {
                app.label.to_ascii_lowercase().contains(&needle)
                    || app.package_name.to_ascii_lowercase().contains(&needle)
            })
            .collect()
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.selected_index
    }

    pub fn select(&mut self, index: usize) -> bool {
        if index < self.filtered_apps().len() {
            self.selected_index = Some(index);
            true
        } else {
            false
        }
    }

    /// Produce the launch [`Intent`] for a given installed package shown in the launcher.
    pub fn launch_intent_for_package(&self, package_name: &str) -> Option<Intent> {
        let entry = self.apps.iter().find(|a| a.package_name == package_name)?;
        Some(Intent::main_launcher(
            &entry.package_name,
            &entry.main_activity,
        ))
    }

    /// Produce the launch [`Intent`] for the app at `filtered_index`.
    pub fn launch_intent_at(&self, filtered_index: usize) -> Option<Intent> {
        let entry = *self.filtered_apps().get(filtered_index)?;
        Some(Intent::main_launcher(
            &entry.package_name,
            &entry.main_activity,
        ))
    }

    /// Bootstrap an [`ActivityStack`] and launcher state for the requested [`LaunchMode`].
    pub fn bootstrap_launch_mode(
        &mut self,
        mode: &LaunchMode,
        registry: &PackageRegistry,
        stack: &mut ActivityStack,
    ) -> ZydraResult<LaunchBootstrapResult> {
        self.refresh(registry);
        match mode {
            LaunchMode::MiniLauncher => {
                let id = stack.start_pinned_root(Self::launcher_intent())?;
                Ok(LaunchBootstrapResult::MiniLauncher {
                    activity_id: id,
                    app_count: self.apps.len(),
                })
            }
            LaunchMode::DirectApk { package, activity } => {
                let intent = match activity {
                    Some(act) => Intent::main_launcher(package, act),
                    None => registry
                        .resolve_main_launcher_intent(package)
                        .ok_or_else(|| {
                            ZydraError::NotFound(format!(
                                "no launchable main activity for package '{package}'"
                            ))
                        })?,
                };
                let component = intent.component.clone().unwrap();
                let id = stack.start_activity(intent)?;
                Ok(LaunchBootstrapResult::DirectApp {
                    activity_id: id,
                    component,
                })
            }
            LaunchMode::Headless { package } => {
                if let Some(pkg) = package {
                    let intent = registry
                        .resolve_main_launcher_intent(pkg)
                        .ok_or_else(|| {
                            ZydraError::NotFound(format!(
                                "no launchable main activity for headless package '{pkg}'"
                            ))
                        })?;
                    let component = intent.component.clone().unwrap();
                    let id = stack.start_activity(intent)?;
                    Ok(LaunchBootstrapResult::DirectApp {
                        activity_id: id,
                        component,
                    })
                } else {
                    Ok(LaunchBootstrapResult::HeadlessIdle)
                }
            }
        }
    }
}
