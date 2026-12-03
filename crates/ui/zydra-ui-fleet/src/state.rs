//! State model, filtering, batch operations, RAM budget diagnostics, and APK drop validation
//! for Zydra's Fleet Workspace.

use gpui::{Image, ImageFormat, RenderImage};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zydra_proto::{DEFAULT_ADB_SERVER_PORT, DEFAULT_API_PORT, DaemonStatus};
use zydra_theme::{Locale, ResolvedTheme, Strings};
use zydra_types::{
    InstanceId, InstanceMetrics, InstanceProfile, InstanceStatus, InstalledPackage,
    RamBudgetStatus,
};

/// Number of columns tracked in the rolling VYRA dot-matrix activity timeline strip.
pub const EVENT_TIMELINE_BUCKETS: usize = 28;

/// Maximum dot height (`0..=5`) for a single column in the dot-matrix activity timeline.
pub const MAX_EVENT_BUCKET_LEVEL: u8 = 5;

/// Supported Android package archive extensions for drag-and-drop installation.
pub const SUPPORTED_APK_EXTENSIONS: &[&str] = &["apk", "apks", "xapk", "apkm"];

/// Returns `true` if `path` has a supported Android package extension
/// (`.apk`, `.apks`, `.xapk`, `.apkm`, case-insensitive).
pub fn is_supported_apk_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            let lower = ext.to_ascii_lowercase();
            SUPPORTED_APK_EXTENSIONS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

/// Partition dropped paths into `(accepted_apks, rejected_paths)`.
pub fn partition_dropped_apk_paths(paths: &[PathBuf]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut accepted = Vec::new();
    let mut rejected = Vec::new();
    for path in paths {
        if is_supported_apk_path(path) {
            accepted.push(path.clone());
        } else {
            rejected.push(path.clone());
        }
    }
    (accepted, rejected)
}

/// Primary workspace navigation tabs driven by the outer desktop shell & workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FleetNavTab {
    #[default]
    Instances,
    Apps,
    ApiAndMcp,
}

impl FleetNavTab {
    pub const ALL: [Self; 3] = [Self::Instances, Self::Apps, Self::ApiAndMcp];

    pub fn label(self) -> &'static str {
        match self {
            Self::Instances => "Instances",
            Self::Apps => "Apps",
            Self::ApiAndMcp => "API & MCP",
        }
    }

    pub fn localized_label(self, t: &'static Strings) -> &'static str {
        match self {
            Self::Instances => t.nav_fleet,
            Self::Apps => t.nav_apps,
            Self::ApiAndMcp => t.nav_api_mcp,
        }
    }
}

/// Dual view presentation mode for the Instances center pane (`Table` | `Grid`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FleetViewMode {
    #[default]
    Table,
    Grid,
}

impl FleetViewMode {
    pub const ALL: [Self; 2] = [Self::Table, Self::Grid];

    pub fn label(self) -> &'static str {
        match self {
            Self::Table => "Table",
            Self::Grid => "Grid",
        }
    }

    pub fn localized_label(self, t: &'static Strings) -> &'static str {
        match self {
            Self::Table => t.view_table,
            Self::Grid => t.view_grid,
        }
    }
}

/// Filter pills for the Live Fleet Grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FleetFilter {
    #[default]
    All,
    Running,
    Headless,
    Stopped,
}

impl FleetFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Running, Self::Headless, Self::Stopped];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Running => "Running",
            Self::Headless => "Headless",
            Self::Stopped => "Stopped",
        }
    }

    pub fn localized_label(self, t: &'static Strings) -> &'static str {
        match self {
            Self::All => t.filter_all,
            Self::Running => t.filter_running,
            Self::Headless => t.filter_headless,
            Self::Stopped => t.filter_stopped,
        }
    }

    pub fn matches(self, status: InstanceStatus) -> bool {
        match self {
            Self::All => true,
            Self::Running => matches!(
                status,
                InstanceStatus::Running | InstanceStatus::Starting
            ),
            Self::Headless => matches!(status, InstanceStatus::Headless),
            Self::Stopped => matches!(
                status,
                InstanceStatus::Stopped | InstanceStatus::Paused | InstanceStatus::Error
            ),
        }
    }
}

/// Interactive `GeistMono` Language Tab Pills inside the `API & MCP` Charcoal code panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SnippetLanguage {
    #[default]
    ClaudeMcp,
    Adb,
    Curl,
    TypeScript,
    Python,
}

impl SnippetLanguage {
    pub const ALL: [Self; 5] = [
        Self::ClaudeMcp,
        Self::Adb,
        Self::Curl,
        Self::TypeScript,
        Self::Python,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeMcp => "Claude MCP",
            Self::Adb => "ADB",
            Self::Curl => "cURL",
            Self::TypeScript => "TypeScript",
            Self::Python => "Python",
        }
    }
}

/// RAM budget severity tier computed from `RamBudgetStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RamBudgetSeverity {
    /// Under 75% of budget.
    Normal,
    /// Between 75% and 89.9% of budget.
    Elevated,
    /// 90% or above budget — warn user before starting additional instances.
    Critical,
}

/// Single virtual Android instance entry rendered in the Fleet Grid.
#[derive(Clone)]
pub struct FleetInstanceItem {
    pub profile: InstanceProfile,
    pub metrics: InstanceMetrics,
    /// Optional live PNG framebuffer converted into a GPUI `Image`.
    pub frame_image: Option<Arc<Image>>,
    /// Double-buffered pre-decoded GPU texture so Fleet card previews swap without flashing.
    pub displayed_render_image: Option<Arc<RenderImage>>,
    pub decoded_source_image: Option<Arc<Image>>,
    /// Rolling RAM usage samples (MB) for the bespoke monochrome card sparkline.
    pub ram_history_mb: Vec<f32>,
    /// Rolling FPS samples for telemetry sparkline.
    pub fps_history: Vec<f32>,
}

impl FleetInstanceItem {
    pub fn new(profile: InstanceProfile, metrics: InstanceMetrics) -> Self {
        let initial_ram = metrics.rss_mb as f32;
        let initial_fps = metrics.fps;
        Self {
            profile,
            metrics,
            frame_image: None,
            displayed_render_image: None,
            decoded_source_image: None,
            ram_history_mb: if initial_ram > 0.0 {
                vec![initial_ram * 0.72, initial_ram * 0.88, initial_ram]
            } else {
                Vec::new()
            },
            fps_history: if initial_fps > 0.0 {
                vec![initial_fps]
            } else {
                Vec::new()
            },
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self.profile.status,
            InstanceStatus::Running | InstanceStatus::Headless | InstanceStatus::Starting
        )
    }

    /// Push a fresh live telemetry sample into the rolling sparkline history (max 24 points).
    pub fn push_metrics(&mut self, metrics: InstanceMetrics) {
        self.metrics = metrics;
        const MAX_SAMPLES: usize = 24;
        self.ram_history_mb.push(metrics.rss_mb as f32);
        if self.ram_history_mb.len() > MAX_SAMPLES {
            self.ram_history_mb.remove(0);
        }
        self.fps_history.push(metrics.fps);
        if self.fps_history.len() > MAX_SAMPLES {
            self.fps_history.remove(0);
        }
    }

    /// Replace the live preview frame from raw PNG bytes.
    /// Returns `true` only when the PNG content hash actually changed.
    pub fn set_frame_png(&mut self, png_bytes: Vec<u8>) -> bool {
        if png_bytes.is_empty() {
            self.displayed_render_image = None;
            self.decoded_source_image = None;
            return self.frame_image.take().is_some();
        }
        let next = Arc::new(Image::from_bytes(ImageFormat::Png, png_bytes));
        if self
            .frame_image
            .as_ref()
            .is_some_and(|cur| cur.id() == next.id())
        {
            return false;
        }
        self.frame_image = Some(next);
        true
    }
}

/// Event/command enum emitted by [`crate::FleetWorkspaceView`] so `apps/zydra-desktop`
/// wires real `InstanceController` async calls effortlessly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FleetAction {
    CreateInstance {
        name: Option<String>,
    },
    OpenPlayer(InstanceId),
    StartInstance {
        id: InstanceId,
        headless: bool,
    },
    StopInstance(InstanceId),
    ToggleHeadless {
        id: InstanceId,
        headless: bool,
    },
    CloneInstance {
        id: InstanceId,
        new_name: String,
    },
    DeleteInstance(InstanceId),
    BatchStart(Vec<InstanceId>),
    BatchStop(Vec<InstanceId>),
    BatchClone(Vec<InstanceId>),
    BatchToggleHeadless(Vec<InstanceId>),
    InstallApk {
        target_instance: Option<InstanceId>,
        paths: Vec<PathBuf>,
    },
    OpenInstallApkDialog,
    LaunchPackage {
        instance_id: InstanceId,
        package_name: String,
    },
    UninstallPackage {
        instance_id: InstanceId,
        package_name: String,
    },
    CopySnippet {
        label: String,
        content: String,
    },
    Refresh,
}

/// Complete reactive state backing [`crate::FleetWorkspaceView`].
#[derive(Clone)]
pub struct FleetState {
    pub instances: Vec<FleetInstanceItem>,
    pub ram_budget: RamBudgetStatus,
    pub daemon_status: Option<DaemonStatus>,
    pub active_tab: FleetNavTab,
    pub view_mode: FleetViewMode,
    pub theme: ResolvedTheme,
    pub locale: Locale,
    pub filter: FleetFilter,
    pub search_query: String,
    pub selected_ids: BTreeSet<InstanceId>,
    pub snippet_language: SnippetLanguage,
    pub apk_drag_active: bool,
    pub last_drop_feedback: Option<String>,
    pub copied_snippet_label: Option<String>,
    /// Rolling 28-column activity timeline (`0..=5`) powering the dot-matrix pulse strip.
    pub event_buckets: Vec<u8>,
    /// Rolling fleet average RAM samples (MB) powering the Bento wave sparkline.
    pub ram_wave_history: Vec<f32>,
    /// Incremented whenever tab, filter, or view mode changes.
    pub transition_epoch: u64,
}

impl Default for FleetState {
    fn default() -> Self {
        Self::new()
    }
}

impl FleetState {
    pub fn new() -> Self {
        Self {
            instances: Vec::new(),
            ram_budget: RamBudgetStatus {
                host_total_mb: 16_384,
                budget_mb: 12_288,
                used_mb: 0,
                available_mb: 12_288,
                running_instances: 0,
                max_recommended_instances: 16,
            },
            daemon_status: None,
            active_tab: FleetNavTab::Instances,
            view_mode: FleetViewMode::Table,
            theme: ResolvedTheme::Dark,
            locale: Locale::En,
            filter: FleetFilter::All,
            search_query: String::new(),
            selected_ids: BTreeSet::new(),
            snippet_language: SnippetLanguage::ClaudeMcp,
            apk_drag_active: false,
            last_drop_feedback: None,
            copied_snippet_label: None,
            event_buckets: vec![0; EVENT_TIMELINE_BUCKETS],
            ram_wave_history: Vec::new(),
            transition_epoch: 0,
        }
    }

    /// Switch workspace navigation tab and bump `transition_epoch`.
    pub fn set_tab(&mut self, tab: FleetNavTab) {
        if self.active_tab != tab {
            self.active_tab = tab;
            self.transition_epoch = self.transition_epoch.wrapping_add(1);
        }
    }

    /// Switch Instances presentation between dense `Table` and device `Grid`.
    pub fn set_view_mode(&mut self, mode: FleetViewMode) {
        if self.view_mode != mode {
            self.view_mode = mode;
            self.transition_epoch = self.transition_epoch.wrapping_add(1);
        }
    }

    /// Synchronize the active Light (`Warm-Alabaster`) or Dark (`Warm-Obsidian`) theme.
    pub fn set_theme(&mut self, mode: ResolvedTheme) {
        self.theme = mode;
    }

    /// Synchronize the active 6-language Desktop UI locale.
    pub fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
    }

    /// Push a single activity sample (`0..=5`) into the rolling 28-column dot-matrix timeline.
    pub fn record_activity_level(&mut self, level: u8) {
        let clamped = level.min(MAX_EVENT_BUCKET_LEVEL);
        if self.event_buckets.len() < EVENT_TIMELINE_BUCKETS {
            let missing = EVENT_TIMELINE_BUCKETS - self.event_buckets.len();
            let mut padded = vec![0; missing];
            padded.extend_from_slice(&self.event_buckets);
            self.event_buckets = padded;
        } else if self.event_buckets.len() > EVENT_TIMELINE_BUCKETS {
            let excess = self.event_buckets.len() - EVENT_TIMELINE_BUCKETS;
            self.event_buckets.drain(0..excess);
        }
        if !self.event_buckets.is_empty() {
            self.event_buckets.remove(0);
        }
        self.event_buckets.push(clamped);
    }

    /// Compute an activity pulse intensity (`0..=5`) from a single instance telemetry snapshot.
    fn activity_level_from_metrics(id: &InstanceId, metrics: &InstanceMetrics) -> u8 {
        if metrics.rss_mb <= 0.0 && metrics.fps <= 0.0 && metrics.cpu_pct <= 0.0 {
            return 0;
        }
        let mut level: u8 = 1;
        if metrics.fps >= 25.0 || metrics.rss_mb >= 140.0 {
            level += 1;
        }
        if metrics.fps >= 55.0 || metrics.rss_mb >= 240.0 {
            level += 1;
        }
        if metrics.cpu_pct >= 18.0 || metrics.rss_mb >= 360.0 {
            level += 1;
        }
        // Subtle deterministic jitter for high-load live workers so concurrent fleet streams
        // show organic rhythm in the dot-matrix timeline.
        let id_salt = id.as_str().bytes().fold(0u8, |acc, b| acc.wrapping_add(b));
        if metrics.cpu_pct >= 45.0 || (metrics.fps >= 58.0 && id_salt.is_multiple_of(3)) {
            level += 1;
        }
        level.min(MAX_EVENT_BUCKET_LEVEL)
    }

    /// Push the current fleet average RAM into the rolling Bento wave history.
    fn record_ram_wave_sample(&mut self) {
        const MAX_WAVE_SAMPLES: usize = 20;
        let avg = self.avg_ram_mb() as f32;
        if avg <= 0.0 && self.ram_wave_history.is_empty() {
            return;
        }
        self.ram_wave_history.push(avg);
        if self.ram_wave_history.len() > MAX_WAVE_SAMPLES {
            self.ram_wave_history.remove(0);
        }
    }

    /// Switch filter pill and bump `transition_epoch`.
    pub fn set_filter(&mut self, filter: FleetFilter) {
        if self.filter != filter {
            self.filter = filter;
            self.transition_epoch = self.transition_epoch.wrapping_add(1);
        }
    }

    /// Update search query string.
    pub fn set_search_query(&mut self, query: impl Into<String>) {
        self.search_query = query.into();
    }

    /// Return all instances matching the current [`FleetFilter`] and `search_query`.
    pub fn filtered_instances(&self) -> Vec<&FleetInstanceItem> {
        let q = self.search_query.trim().to_ascii_lowercase();
        self.instances
            .iter()
            .filter(|item| self.filter.matches(item.profile.status))
            .filter(|item| {
                if q.is_empty() {
                    return true;
                }
                item.profile.name.to_ascii_lowercase().contains(&q)
                    || item.profile.id.as_str().to_ascii_lowercase().contains(&q)
                    || item.profile.identity.model.to_ascii_lowercase().contains(&q)
                    || item
                        .profile
                        .adb_port
                        .map(|p| p.to_string().contains(&q))
                        .unwrap_or(false)
                    || item.profile.installed_packages.iter().any(|pkg| {
                        pkg.package_name.to_ascii_lowercase().contains(&q)
                            || pkg.label.to_ascii_lowercase().contains(&q)
                    })
            })
            .collect()
    }

    /// Count of currently active (Running, Headless, or Starting) instances.
    pub fn active_instance_count(&self) -> usize {
        self.instances.iter().filter(|item| item.is_active()).count()
    }

    /// Count of instances in each status bucket.
    pub fn count_for_filter(&self, filter: FleetFilter) -> usize {
        self.instances
            .iter()
            .filter(|item| filter.matches(item.profile.status))
            .count()
    }

    /// Average boot time in milliseconds across instances that reported a non-zero `boot_ms`.
    pub fn avg_boot_time_ms(&self) -> u64 {
        let mut sum: u64 = 0;
        let mut count: u64 = 0;
        for item in &self.instances {
            if item.metrics.boot_ms > 0 {
                sum += item.metrics.boot_ms;
                count += 1;
            }
        }
        if count == 0 { 0 } else { sum / count }
    }

    /// Average resident memory (MB) across instances reporting positive RSS.
    pub fn avg_ram_mb(&self) -> f64 {
        let mut sum = 0.0_f64;
        let mut count = 0_u64;
        for item in &self.instances {
            if item.metrics.rss_mb > 0.0 {
                sum += item.metrics.rss_mb;
                count += 1;
            }
        }
        if count == 0 {
            0.0
        } else {
            sum / count as f64
        }
    }

    /// Build 16 normalized capsule bar heights and active slot count for Bento Tile 1.
    pub fn active_capsule_bars(&self) -> (Vec<f32>, usize) {
        const TOTAL_BARS: usize = 16;
        let mut active_heights: Vec<f32> = self
            .instances
            .iter()
            .filter(|i| i.is_active())
            .take(TOTAL_BARS)
            .map(|i| {
                let cap = i.profile.limits.max_ram_mb.max(256) as f32;
                if i.metrics.rss_mb > 0.0 {
                    (i.metrics.rss_mb as f32 / cap).clamp(0.36, 1.0)
                } else {
                    0.56
                }
            })
            .collect();
        let active_count = active_heights.len();

        // Subtle architectural idle heights for remaining capacity slots
        const IDLE_PATTERN: [f32; 8] = [0.24, 0.34, 0.28, 0.40, 0.26, 0.36, 0.30, 0.22];
        while active_heights.len() < TOTAL_BARS {
            let idx = active_heights.len();
            active_heights.push(IDLE_PATTERN[idx % IDLE_PATTERN.len()]);
        }

        (active_heights, active_count)
    }

    /// Return smooth RAM samples for Bento Tile 2's wave sparkline canvas.
    pub fn fleet_ram_wave_samples(&self) -> Vec<f32> {
        if self.ram_wave_history.len() >= 3 {
            return self.ram_wave_history.clone();
        }
        let avg = self.avg_ram_mb() as f32;
        if avg > 0.0 {
            vec![
                avg * 0.78,
                avg * 0.86,
                avg * 0.82,
                avg * 0.91,
                avg * 0.96,
                avg * 0.93,
                avg * 0.98,
                avg,
            ]
        } else {
            vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
        }
    }

    /// Used RAM as a fraction of the configured budget (clamped to `[0.0, 1.0]`).
    pub fn ram_usage_fraction(&self) -> f32 {
        let denom = self.ram_budget.budget_mb.max(1) as f32;
        (self.ram_budget.used_mb as f32 / denom).clamp(0.0, 1.0)
    }

    /// Severity classification for host RAM budget guardrails (16 GB Apple Silicon target).
    pub fn ram_budget_severity(&self) -> RamBudgetSeverity {
        let denom = self.ram_budget.budget_mb.max(1) as f64;
        let ratio = self.ram_budget.used_mb as f64 / denom;
        if ratio >= 0.90 {
            RamBudgetSeverity::Critical
        } else if ratio >= 0.75 {
            RamBudgetSeverity::Elevated
        } else {
            RamBudgetSeverity::Normal
        }
    }

    /// Optional human-readable warning when RAM usage crosses 75% or 90% of budget.
    pub fn ram_budget_warning(&self) -> Option<String> {
        let pct = (self.ram_usage_fraction() * 100.0).round() as u32;
        match self.ram_budget_severity() {
            RamBudgetSeverity::Normal => None,
            RamBudgetSeverity::Elevated => Some(format!(
                "RAM budget at {pct}% ({} / {} MB) — consider switching idle devices to Headless",
                self.ram_budget.used_mb, self.ram_budget.budget_mb
            )),
            RamBudgetSeverity::Critical => Some(format!(
                "RAM budget critical ({pct}%, {} / {} MB) — stop or headless instances before starting more",
                self.ram_budget.used_mb, self.ram_budget.budget_mb
            )),
        }
    }

    /// Toggle an instance ID in the batch selection set.
    pub fn toggle_select(&mut self, id: &InstanceId) {
        if !self.selected_ids.remove(id) {
            self.selected_ids.insert(id.clone());
        }
    }

    /// Select all currently visible (filtered) instances.
    pub fn select_all_visible(&mut self) {
        let visible: Vec<InstanceId> = self
            .filtered_instances()
            .into_iter()
            .map(|i| i.profile.id.clone())
            .collect();
        self.selected_ids.extend(visible);
    }

    /// Clear batch selection.
    pub fn clear_selection(&mut self) {
        self.selected_ids.clear();
    }

    /// Target IDs for batch actions (`Start All`, `Stop All`, `Clone`, `Toggle Headless`):
    /// uses selected instances when non-empty, otherwise all currently visible filtered instances.
    pub fn batch_target_ids(&self) -> Vec<InstanceId> {
        if !self.selected_ids.is_empty() {
            self.instances
                .iter()
                .filter(|item| self.selected_ids.contains(&item.profile.id))
                .map(|item| item.profile.id.clone())
                .collect()
        } else {
            self.filtered_instances()
                .into_iter()
                .map(|item| item.profile.id.clone())
                .collect()
        }
    }

    /// Insert or update an instance while preserving its live preview frame and sparkline history.
    pub fn upsert_instance(&mut self, profile: InstanceProfile, metrics: InstanceMetrics) {
        let id = profile.id.clone();
        if let Some(existing) = self
            .instances
            .iter_mut()
            .find(|item| item.profile.id == profile.id)
        {
            existing.profile = profile;
            existing.push_metrics(metrics);
        } else {
            self.instances.push(FleetInstanceItem::new(profile, metrics));
        }
        let level = Self::activity_level_from_metrics(&id, &metrics);
        self.record_activity_level(level);
        self.record_ram_wave_sample();
    }

    /// Replace the full instance list (preserving sparklines & live frames by `InstanceId`).
    pub fn sync_profiles(&mut self, profiles: Vec<InstanceProfile>) {
        let mut old_by_id: std::collections::HashMap<InstanceId, FleetInstanceItem> = self
            .instances
            .drain(..)
            .map(|item| (item.profile.id.clone(), item))
            .collect();

        for profile in profiles {
            if let Some(mut old) = old_by_id.remove(&profile.id) {
                old.profile = profile;
                self.instances.push(old);
            } else {
                self.instances
                    .push(FleetInstanceItem::new(profile, InstanceMetrics::default()));
            }
        }

        // Prune selected IDs that no longer exist
        let valid_ids: BTreeSet<InstanceId> =
            self.instances.iter().map(|i| i.profile.id.clone()).collect();
        self.selected_ids.retain(|id| valid_ids.contains(id));

        // Record a profile-refresh pulse into the rolling dot-matrix timeline
        let active = self.active_instance_count();
        let pulse = if active == 0 {
            if self.instances.is_empty() { 0 } else { 1 }
        } else {
            (1 + ((active + 1) / 3) as u8).min(MAX_EVENT_BUCKET_LEVEL)
        };
        self.record_activity_level(pulse);
    }

    /// Update live telemetry metrics for an existing instance.
    pub fn update_metrics(&mut self, id: &InstanceId, metrics: InstanceMetrics) {
        if let Some(item) = self.instances.iter_mut().find(|i| &i.profile.id == id) {
            item.push_metrics(metrics);
            let level = Self::activity_level_from_metrics(id, &metrics);
            self.record_activity_level(level);
            self.record_ram_wave_sample();
        }
    }

    /// Update the live preview frame PNG for an existing instance.
    pub fn update_frame_png(&mut self, id: &InstanceId, png_bytes: Vec<u8>) -> bool {
        if let Some(item) = self.instances.iter_mut().find(|i| &i.profile.id == id) {
            return item.set_frame_png(png_bytes);
        }
        false
    }

    /// Validate dropped files, record human-readable feedback, and return accepted APK paths.
    pub fn handle_dropped_paths(&mut self, paths: &[PathBuf]) -> Vec<PathBuf> {
        self.apk_drag_active = false;
        let (accepted, rejected) = partition_dropped_apk_paths(paths);
        if accepted.is_empty() {
            self.last_drop_feedback = Some(format!(
                "Unsupported file(s) ignored ({}) — drop .apk, .apks, .xapk, or .apkm",
                rejected.len()
            ));
        } else if rejected.is_empty() {
            self.last_drop_feedback = Some(format!(
                "Queued {} package(s) for installation",
                accepted.len()
            ));
        } else {
            self.last_drop_feedback = Some(format!(
                "Queued {} package(s); skipped {} unsupported file(s)",
                accepted.len(),
                rejected.len()
            ));
        }
        accepted
    }

    /// Collect all installed packages across the entire fleet for the `Apps` tab.
    pub fn all_installed_packages(&self) -> Vec<(InstanceId, String, InstalledPackage)> {
        let q = self.search_query.trim().to_ascii_lowercase();
        let mut rows = Vec::new();
        for inst in &self.instances {
            for pkg in &inst.profile.installed_packages {
                if q.is_empty()
                    || pkg.package_name.to_ascii_lowercase().contains(&q)
                    || pkg.label.to_ascii_lowercase().contains(&q)
                    || inst.profile.name.to_ascii_lowercase().contains(&q)
                {
                    rows.push((inst.profile.id.clone(), inst.profile.name.clone(), pkg.clone()));
                }
            }
        }
        rows
    }

    /// Active API bind string for the `API & MCP` tab.
    pub fn api_endpoint(&self) -> String {
        self.daemon_status
            .as_ref()
            .map(|d| d.api_bind.clone())
            .unwrap_or_else(|| format!("127.0.0.1:{DEFAULT_API_PORT}"))
    }

    /// Active ADB server port.
    pub fn adb_server_port(&self) -> u16 {
        self.daemon_status
            .as_ref()
            .and_then(|d| d.adb_server_port)
            .unwrap_or(DEFAULT_ADB_SERVER_PORT)
    }

    /// First running instance's ADB port (or default `5555`) for copy-ready snippets.
    pub fn primary_adb_device_port(&self) -> u16 {
        self.instances
            .iter()
            .find_map(|i| i.profile.adb_port)
            .unwrap_or(5555)
    }

    /// Copy-ready snippet content for each interactive `GeistMono` Language Tab Pill.
    pub fn snippet_for(&self, lang: SnippetLanguage) -> (&'static str, String) {
        let api = self.api_endpoint();
        let adb_port = self.primary_adb_device_port();
        match lang {
            SnippetLanguage::ClaudeMcp => (
                "mcp-setup.sh",
                "# Register Zydra MCP server for Claude Code / AI agents\n\
                 claude mcp add zydra -- zydra mcp\n\n\
                 # Verify exposed agent tools (lease, screenshot, ui_tree, tap, logcat)\n\
                 zydra mcp --list-tools"
                    .to_string(),
            ),
            SnippetLanguage::Adb => (
                "adb-bridge.sh",
                format!(
                    "# Connect standard Android SDK adb directly to Zydra\n\
                     adb connect 127.0.0.1:{adb_port}\n\
                     adb devices -l\n\n\
                     # Install APK & stream logcat from native arm64-v8a worker\n\
                     adb -s 127.0.0.1:{adb_port} install -r app-release.apk\n\
                     adb -s 127.0.0.1:{adb_port} logcat -v time"
                ),
            ),
            SnippetLanguage::Curl => (
                "rest-api.sh",
                format!(
                    "# List all virtual Android instances & RAM budget\n\
                     curl http://{api}/v1/instances\n\n\
                     # Lease an ephemeral headless device for automated QA\n\
                     curl -X POST http://{api}/v1/leases \\\n  \
                       -H 'Content-Type: application/json' \\\n  \
                       -d '{{\"holder\":\"ci-agent\",\"headless\":true,\"ttl_seconds\":300}}'"
                ),
            ),
            SnippetLanguage::TypeScript => (
                "zydra-client.ts",
                format!(
                    "const base = \"http://{api}/v1\";\n\
                     const instances = await fetch(`${{base}}/instances`).then(r => r.json());\n\n\
                     await fetch(`${{base}}/instances/${{instances[0].id}}/input`, {{\n  \
                       method: \"POST\",\n  \
                       headers: {{ \"Content-Type\": \"application/json\" }},\n  \
                       body: JSON.stringify({{ type: \"tap\", x: 540, y: 1200 }})\n\
                     }});"
                ),
            ),
            SnippetLanguage::Python => (
                "zydra_fleet.py",
                format!(
                    "import requests\n\n\
                     base = \"http://{api}/v1\"\n\
                     fleet = requests.get(f\"{{base}}/instances\").json()\n\
                     print(f\"Active Zydra fleet: {{len(fleet)}} devices\")\n\n\
                     png = requests.post(f\"{{base}}/instances/{{fleet[0]['id']}}/screencap\").json()\n\
                     print(f\"Captured {{png['width']}}x{{png['height']}} PNG\")"
                ),
            ),
        }
    }
}
