//! `PackageRegistry` backing `android.content.pm.PackageManager`.

use crate::intent::{ComponentName, Intent, IntentFilter, IntentResolver, ResolvedComponent};
use std::collections::BTreeMap;
use zydra_types::InstalledPackage;

/// Backing store for installed Android packages and their intent-filter registrations.
#[derive(Debug, Clone, Default)]
pub struct PackageRegistry {
    packages: BTreeMap<String, InstalledPackage>,
    resolver: IntentResolver,
}

impl PackageRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Populate registry from a persisted list of [`InstalledPackage`]s.
    pub fn from_packages(packages: impl IntoIterator<Item = InstalledPackage>) -> Self {
        let mut registry = Self::new();
        for pkg in packages {
            registry.register_package(pkg);
        }
        registry
    }

    /// Register or replace an [`InstalledPackage`]. Automatically registers a launcher
    /// `IntentFilter` (`ACTION_MAIN` + `CATEGORY_LAUNCHER`) when `main_activity` is present.
    pub fn register_package(&mut self, pkg: InstalledPackage) {
        self.register_package_with_filters(pkg, Vec::new());
    }

    /// Register a package along with additional `(activity_class, IntentFilter)` declarations.
    pub fn register_package_with_filters(
        &mut self,
        pkg: InstalledPackage,
        extra_filters: Vec<(String, IntentFilter)>,
    ) {
        let pkg_name = pkg.package_name.clone();
        self.resolver.unregister_package(&pkg_name);

        if let Some(main_activity) = &pkg.main_activity {
            let component = ComponentName::new(&pkg_name, main_activity);
            self.resolver.register(component, IntentFilter::launcher());
        }

        for (class_name, filter) in extra_filters {
            let component = ComponentName::new(&pkg_name, class_name);
            self.resolver.register(component, filter);
        }

        self.packages.insert(pkg_name, pkg);
    }

    /// Register an additional [`IntentFilter`] for an already-installed package component.
    pub fn add_intent_filter(
        &mut self,
        package_name: &str,
        class_name: &str,
        filter: IntentFilter,
    ) -> bool {
        if !self.packages.contains_key(package_name) {
            return false;
        }
        let component = ComponentName::new(package_name, class_name);
        self.resolver.register(component, filter);
        true
    }

    /// Remove an installed package and all of its registered intent filters.
    pub fn unregister_package(&mut self, package_name: &str) -> Option<InstalledPackage> {
        self.resolver.unregister_package(package_name);
        self.packages.remove(package_name)
    }

    pub fn get_package(&self, package_name: &str) -> Option<&InstalledPackage> {
        self.packages.get(package_name)
    }

    pub fn is_installed(&self, package_name: &str) -> bool {
        self.packages.contains_key(package_name)
    }

    pub fn len(&self) -> usize {
        self.packages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }

    /// Return all installed packages ordered deterministically by `package_name`.
    pub fn list_packages(&self) -> Vec<InstalledPackage> {
        self.packages.values().cloned().collect()
    }

    /// Return installed packages that declare a launchable main activity, sorted by label.
    pub fn launcher_packages(&self) -> Vec<InstalledPackage> {
        let mut list: Vec<InstalledPackage> = self
            .packages
            .values()
            .filter(|p| p.main_activity.is_some())
            .cloned()
            .collect();
        list.sort_by(|a, b| {
            a.label
                .to_ascii_lowercase()
                .cmp(&b.label.to_ascii_lowercase())
                .then_with(|| a.package_name.cmp(&b.package_name))
        });
        list
    }

    /// Resolve a package's main launcher [`Intent`], matching Android's `getLaunchIntentForPackage`.
    pub fn resolve_main_launcher_intent(&self, package_name: &str) -> Option<Intent> {
        let pkg = self.packages.get(package_name)?;
        let main = pkg.main_activity.as_deref()?;
        Some(Intent::main_launcher(&pkg.package_name, main))
    }

    /// Resolve an explicit or implicit [`Intent`] to the best matching component.
    pub fn resolve_intent(&self, intent: &Intent) -> Option<ResolvedComponent> {
        self.resolver.resolve(intent)
    }

    /// Return all activity components matching the given [`Intent`].
    pub fn query_intent_activities(&self, intent: &Intent) -> Vec<ResolvedComponent> {
        self.resolver.query_intent_activities(intent)
    }

    /// Query packages whose `package_name` or `label` contains `query` (case-insensitive).
    pub fn search_packages(&self, query: &str) -> Vec<InstalledPackage> {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return self.list_packages();
        }
        self.packages
            .values()
            .filter(|p| {
                p.package_name.to_ascii_lowercase().contains(&needle)
                    || p.label.to_ascii_lowercase().contains(&needle)
            })
            .cloned()
            .collect()
    }
}
