//! Clean-room Android 14 (API 34) core application framework for Zydra.
//!
//! Provides:
//! - [`Bundle`] & [`BundleValue`] typed key-value bags
//! - [`Intent`], [`ComponentName`], [`IntentFilter`], and [`IntentResolver`]
//! - [`ActivityLifecycle`] state machine and [`ActivityStack`] back-stack
//! - [`SharedPreferences`] persisted as JSON inside [`zydra_abi::VirtualFs`]
//! - [`PackageRegistry`] (`PackageManager` backing store)
//! - [`Looper`] & [`Handler`] immediate/delayed message queues
//! - [`SystemProperties`] (API 34 defaults from [`zydra_types::DeviceIdentity`]) and [`BinderLite`]
//! - [`MiniLauncherState`] helper for [`zydra_types::LaunchMode::MiniLauncher`]

pub mod activity;
pub mod bundle;
pub mod intent;
pub mod launcher;
pub mod looper;
pub mod package;
pub mod prefs;
pub mod sysprop;

pub use activity::{ActivityLifecycle, ActivityRecord, ActivityStack, LifecycleEvent};
pub use bundle::{Bundle, BundleValue};
pub use intent::{
    ComponentName, Intent, IntentFilter, IntentResolver, ResolvedComponent, ACTION_BOOT_COMPLETED,
    ACTION_DIAL, ACTION_EDIT, ACTION_MAIN, ACTION_PICK, ACTION_SEND, ACTION_VIEW,
    CATEGORY_BROWSABLE, CATEGORY_DEFAULT, CATEGORY_HOME, CATEGORY_LAUNCHER,
    FLAG_ACTIVITY_CLEAR_TASK, FLAG_ACTIVITY_CLEAR_TOP, FLAG_ACTIVITY_NO_HISTORY,
    FLAG_ACTIVITY_SINGLE_TOP, FLAG_ACTIVITY_NEW_TASK,
};
pub use launcher::{
    LaunchBootstrapResult, LauncherAppEntry, MiniLauncherState, MINI_LAUNCHER_ACTIVITY,
    MINI_LAUNCHER_PACKAGE,
};
pub use looper::{Handler, Looper, LooperMessage, MessageCallback, Runnable};
pub use package::PackageRegistry;
pub use prefs::{PrefValue, SharedPreferences, SharedPreferencesEditor};
pub use sysprop::{BinderLite, BinderService, SystemProperties};

use std::sync::Arc;
use zydra_types::DeviceIdentity;

/// Aggregated per-instance core Android 14 framework runtime state.
pub struct FrameworkCore {
    pub packages: PackageRegistry,
    pub activities: ActivityStack,
    pub main_looper: Arc<Looper>,
    pub properties: SystemProperties,
    pub binder: BinderLite,
    pub launcher: MiniLauncherState,
}

impl FrameworkCore {
    pub fn new(identity: &DeviceIdentity) -> Self {
        Self {
            packages: PackageRegistry::new(),
            activities: ActivityStack::new(),
            main_looper: Looper::new_shared(),
            properties: SystemProperties::from_identity(identity),
            binder: BinderLite::new(),
            launcher: MiniLauncherState::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use parking_lot::Mutex;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use zydra_abi::VirtualFs;
    use zydra_types::{
        DeviceIdentity, InstalledPackage, LaunchMode, SnapshotInfo, ZydraError, ZydraResult,
        ANDROID_14_API_LEVEL,
    };

    /// In-memory mock `VirtualFs` for testing `SharedPreferences` without touching host disk.
    struct MockVirtualFs {
        root: PathBuf,
        files: Mutex<BTreeMap<String, Vec<u8>>>,
        dirs: Mutex<BTreeSet<String>>,
    }

    impl MockVirtualFs {
        fn new() -> Self {
            Self {
                root: PathBuf::from("/mock/rootfs"),
                files: Mutex::new(BTreeMap::new()),
                dirs: Mutex::new(BTreeSet::new()),
            }
        }
    }

    impl VirtualFs for MockVirtualFs {
        fn resolve_android_path(&self, android_path: &str) -> ZydraResult<PathBuf> {
            let trimmed = android_path.trim_start_matches('/');
            Ok(self.root.join(trimmed))
        }

        fn read_file(&self, android_path: &str) -> ZydraResult<Vec<u8>> {
            self.files
                .lock()
                .get(android_path)
                .cloned()
                .ok_or_else(|| ZydraError::NotFound(android_path.to_string()))
        }

        fn write_file(&self, android_path: &str, data: &[u8]) -> ZydraResult<()> {
            self.files
                .lock()
                .insert(android_path.to_string(), data.to_vec());
            Ok(())
        }

        fn list_dir(&self, android_path: &str) -> ZydraResult<Vec<String>> {
            let prefix = format!("{}/", android_path.trim_end_matches('/'));
            let files = self.files.lock();
            let entries = files
                .keys()
                .filter_map(|k| k.strip_prefix(&prefix))
                .filter(|rest| !rest.contains('/'))
                .map(ToOwned::to_owned)
                .collect();
            Ok(entries)
        }

        fn mkdir_all(&self, android_path: &str) -> ZydraResult<()> {
            self.dirs.lock().insert(android_path.to_string());
            Ok(())
        }

        fn remove(&self, android_path: &str) -> ZydraResult<()> {
            self.files.lock().remove(android_path);
            Ok(())
        }

        fn root_host_dir(&self) -> &Path {
            &self.root
        }

        fn snapshot_cow(&self, _snapshot_name: &str) -> ZydraResult<SnapshotInfo> {
            Err(ZydraError::Internal("mock snapshot unsupported".into()))
        }

        fn restore_cow(&self, _snapshot_id: &str) -> ZydraResult<()> {
            Err(ZydraError::Internal("mock restore unsupported".into()))
        }

        fn clone_rootfs_to(&self, _dest_dir: &Path) -> ZydraResult<bool> {
            Ok(false)
        }
    }

    fn sample_pkg(package: &str, label: &str, main_activity: Option<&str>) -> InstalledPackage {
        InstalledPackage {
            package_name: package.to_string(),
            label: label.to_string(),
            version_name: "1.0.0".to_string(),
            version_code: 1,
            main_activity: main_activity.map(ToOwned::to_owned),
            split_apks: Vec::new(),
            has_native_arm64: false,
            install_dir: PathBuf::from(format!("/data/app/{package}")),
            size_bytes: 1_024_000,
            installed_at: Utc::now(),
        }
    }

    #[test]
    fn bundle_typed_values_roundtrip() {
        let mut bundle = Bundle::new();
        bundle.put_string("user", "alice");
        bundle.put_int("count", 42);
        bundle.put_long("ts", 1_700_000_000_123);
        bundle.put_float("ratio", 0.75);
        bundle.put_bool("dark_mode", true);
        bundle.put_bytes("token", vec![0xDE, 0xAD, 0xBE, 0xEF]);

        assert_eq!(bundle.get_string("user"), Some("alice"));
        assert_eq!(bundle.get_int("count"), Some(42));
        assert_eq!(bundle.get_long("ts"), Some(1_700_000_000_123));
        assert_eq!(bundle.get_float("ratio"), Some(0.75));
        assert_eq!(bundle.get_bool("dark_mode"), Some(true));
        assert_eq!(bundle.get_bytes("token"), Some(&[0xDE, 0xAD, 0xBE, 0xEF][..]));
        assert_eq!(bundle.get_int("user"), None);

        let json = serde_json::to_string(&bundle).expect("serialize bundle");
        let restored: Bundle = serde_json::from_str(&json).expect("deserialize bundle");
        assert_eq!(bundle, restored);
    }

    #[test]
    fn activity_stack_lifecycle_transitions_and_back_press() {
        let mut stack = ActivityStack::new();
        let launcher_id = stack
            .start_pinned_root(MiniLauncherState::launcher_intent())
            .expect("start pinned launcher");
        assert_eq!(stack.depth(), 1);
        assert_eq!(stack.current_resumed().unwrap().id, launcher_id);

        // Pressing back on a pinned root keeps it alive.
        assert!(!stack.on_back_pressed());
        assert_eq!(stack.depth(), 1);

        // Push MainActivity -> launcher transitions Resumed -> Paused -> Stopped.
        let main_intent = Intent::main_launcher("com.example.shop", ".MainActivity");
        let main_id = stack.start_activity(main_intent).expect("start main");
        assert_eq!(stack.depth(), 2);
        assert_eq!(stack.records()[0].state, ActivityLifecycle::Stopped);
        assert_eq!(stack.current_resumed().unwrap().id, main_id);

        // Push DetailActivity on top.
        let detail_intent = Intent::explicit("com.example.shop", ".DetailActivity")
            .put_extra_string("sku", "SKU-99");
        let detail_id = stack.start_activity(detail_intent).expect("start detail");
        assert_eq!(stack.depth(), 3);
        assert_eq!(stack.records()[1].state, ActivityLifecycle::Stopped);
        assert_eq!(stack.current_resumed().unwrap().id, detail_id);

        // Press Back -> Detail destroyed, Main resumed.
        assert!(stack.on_back_pressed());
        assert_eq!(stack.depth(), 2);
        assert_eq!(stack.current_resumed().unwrap().id, main_id);
        assert_eq!(stack.records()[1].state, ActivityLifecycle::Resumed);

        // Finish top -> Main destroyed, Launcher resumed.
        let finished = stack.finish_top().expect("finish main");
        assert_eq!(finished.id, main_id);
        assert_eq!(finished.state, ActivityLifecycle::Destroyed);
        assert_eq!(stack.current_resumed().unwrap().id, launcher_id);

        // Verify lifecycle log recorded Created -> Started -> Resumed and Paused -> Stopped -> Destroyed.
        let detail_states: Vec<ActivityLifecycle> = stack
            .lifecycle_log()
            .iter()
            .filter(|e| e.activity_id == detail_id)
            .map(|e| e.to)
            .collect();
        assert_eq!(
            detail_states,
            vec![
                ActivityLifecycle::Created,
                ActivityLifecycle::Started,
                ActivityLifecycle::Resumed,
                ActivityLifecycle::Paused,
                ActivityLifecycle::Stopped,
                ActivityLifecycle::Destroyed,
            ]
        );
    }

    #[test]
    fn intent_filter_and_package_registry_resolution() {
        let mut registry = PackageRegistry::new();
        registry.register_package_with_filters(
            sample_pkg("com.example.browser", "Browser", Some(".BrowserActivity")),
            vec![(
                ".BrowserActivity".into(),
                IntentFilter::for_action(ACTION_VIEW)
                    .add_category(CATEGORY_DEFAULT)
                    .add_category(CATEGORY_BROWSABLE)
                    .add_data_scheme("https")
                    .with_priority(10),
            )],
        );
        registry.register_package_with_filters(
            sample_pkg("com.example.docs", "Docs", Some(".DocsActivity")),
            vec![(
                ".DeepLinkActivity".into(),
                IntentFilter::for_action(ACTION_VIEW)
                    .add_category(CATEGORY_DEFAULT)
                    .add_category(CATEGORY_BROWSABLE)
                    .add_data_scheme("https")
                    .add_data_host("docs.zydra.dev")
                    .add_data_path_prefix("/guide")
                    .with_priority(10),
            )],
        );

        // Main launcher resolution
        let launch_intent = registry
            .resolve_main_launcher_intent("com.example.browser")
            .expect("launch intent");
        assert_eq!(
            launch_intent.component,
            Some(ComponentName::new(
                "com.example.browser",
                "com.example.browser.BrowserActivity"
            ))
        );

        // Specific deep link prefers Docs over generic Browser
        let deep_link = Intent::with_action(ACTION_VIEW)
            .add_category(CATEGORY_DEFAULT)
            .add_category(CATEGORY_BROWSABLE)
            .set_data("https://docs.zydra.dev/guide/getting-started");
        let resolved = registry.resolve_intent(&deep_link).expect("resolved deep link");
        assert_eq!(
            resolved.component,
            ComponentName::new("com.example.docs", ".DeepLinkActivity")
        );
        assert_eq!(registry.query_intent_activities(&deep_link).len(), 2);

        // Generic HTTPS URL matches only Browser
        let generic_url = Intent::with_action(ACTION_VIEW)
            .add_category(CATEGORY_DEFAULT)
            .add_category(CATEGORY_BROWSABLE)
            .set_data("https://example.org/hello");
        let resolved_generic = registry
            .resolve_intent(&generic_url)
            .expect("resolved generic");
        assert_eq!(resolved_generic.component.package, "com.example.browser");

        // Unregister removes package and filters
        assert!(registry.unregister_package("com.example.browser").is_some());
        assert!(registry.resolve_intent(&generic_url).is_none());
    }

    #[test]
    fn shared_preferences_persists_json_in_mock_virtual_fs() {
        let vfs = Arc::new(MockVirtualFs::new());
        let prefs = SharedPreferences::open(vfs.clone(), "com.example.app", "settings")
            .expect("open prefs");
        assert_eq!(
            prefs.android_path(),
            "/data/data/com.example.app/shared_prefs/settings.json"
        );

        prefs
            .edit()
            .put_string("theme", "dark")
            .put_int("launch_count", 7)
            .put_long("last_sync", 9_999_999)
            .put_float("font_scale", 1.25)
            .put_bool("analytics", false)
            .put_string_set("tags", vec!["alpha".into(), "beta".into()])
            .commit()
            .expect("commit prefs");

        // Re-open in a fresh SharedPreferences instance backed by the same VirtualFs
        let reopened = SharedPreferences::open(vfs.clone(), "com.example.app", "settings")
            .expect("reopen prefs");
        assert_eq!(reopened.get_string("theme", None).as_deref(), Some("dark"));
        assert_eq!(reopened.get_int("launch_count", 0), 7);
        assert_eq!(reopened.get_long("last_sync", 0), 9_999_999);
        assert_eq!(reopened.get_float("font_scale", 1.0), 1.25);
        assert!(!reopened.get_bool("analytics", true));
        assert_eq!(
            reopened.get_string_set("tags"),
            Some(vec!["alpha".to_string(), "beta".to_string()])
        );

        // Path traversal is blocked
        let bad = SharedPreferences::open(vfs, "../escape", "settings");
        assert!(bad.is_err());
    }

    #[test]
    fn looper_and_handler_dispatch_immediate_and_delayed_messages() {
        let looper = Looper::new_shared();
        let received = Arc::new(Mutex::new(Vec::<(i32, i32)>::new()));
        let recv_clone = Arc::clone(&received);

        let handler = looper.create_handler(Arc::new(move |msg| {
            recv_clone.lock().push((msg.what, msg.arg1));
        }));

        let runnable_hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&runnable_hits);

        handler.send_message_delayed(2, 200, 0, Bundle::new(), 50);
        handler.send_message(1, 100, 0, Bundle::new());
        handler.send_message_delayed(3, 300, 0, Bundle::new(), 25);
        handler.post_delayed(
            move || {
                hits_clone.fetch_add(1, Ordering::SeqCst);
            },
            30,
        );

        // At t=0 only immediate message (what=1) is due
        assert_eq!(looper.dispatch_due(), 1);
        assert_eq!(*received.lock(), vec![(1, 100)]);
        assert_eq!(runnable_hits.load(Ordering::SeqCst), 0);

        // Advance 35ms -> what=3 (t=25) and runnable (t=30) fire
        looper.advance_time_ms(35);
        assert_eq!(looper.dispatch_due(), 2);
        assert_eq!(*received.lock(), vec![(1, 100), (3, 300)]);
        assert_eq!(runnable_hits.load(Ordering::SeqCst), 1);

        // Advance remaining -> what=2 (t=50) fires
        assert_eq!(looper.dispatch_all(), 1);
        assert_eq!(*received.lock(), vec![(1, 100), (3, 300), (2, 200)]);
    }

    #[test]
    fn system_properties_api34_and_binder_lite_service_ipc() {
        let mut identity = DeviceIdentity::default();
        identity.model = "Pixel 8 Pro".into();
        identity.timezone = "America/Los_Angeles".into();

        let props = SystemProperties::from_identity(&identity);
        assert_eq!(props.get("ro.product.model").as_deref(), Some("Pixel 8 Pro"));
        assert_eq!(
            props.get_i32("ro.build.version.sdk", 0),
            ANDROID_14_API_LEVEL as i32
        );
        assert_eq!(props.get("ro.build.version.release").as_deref(), Some("14"));
        assert_eq!(
            props.get("ro.build.fingerprint").as_deref(),
            Some(identity.fingerprint.as_str())
        );
        assert_eq!(
            props.get("persist.sys.timezone").as_deref(),
            Some("America/Los_Angeles")
        );
        assert!(props.set("ro.product.model", "Hacked").is_err());
        props
            .set("persist.sys.timezone", "Asia/Tokyo")
            .expect("mutable prop");
        assert_eq!(
            props.get("persist.sys.timezone").as_deref(),
            Some("Asia/Tokyo")
        );

        struct EchoService;
        impl BinderService for EchoService {
            fn interface_descriptor(&self) -> &str {
                "dev.zydra.IEchoService"
            }

            fn transact(&self, code: u32, data: &Bundle) -> ZydraResult<Bundle> {
                let mut reply = Bundle::new();
                reply.put_int("code", code as i32);
                if let Some(msg) = data.get_string("msg") {
                    reply.put_string("echo", format!("re:{msg}"));
                }
                Ok(reply)
            }
        }

        let binder = BinderLite::new();
        binder.add_service("echo", Arc::new(EchoService));
        assert!(binder.check_service("echo"));

        let mut req = Bundle::new();
        req.put_string("msg", "hello");
        let reply = binder.transact("echo", 7, &req).expect("binder transact");
        assert_eq!(reply.get_int("code"), Some(7));
        assert_eq!(reply.get_string("echo"), Some("re:hello"));
    }

    #[test]
    fn mini_launcher_bootstrap_and_search_filtering() {
        let mut registry = PackageRegistry::new();
        registry.register_package(sample_pkg("com.zydra.notes", "Zydra Notes", Some(".Main")));
        registry.register_package(sample_pkg("com.zydra.calc", "Calculator", Some(".Calc")));
        registry.register_package(sample_pkg("com.zydra.service", "Background Svc", None));

        let mut launcher = MiniLauncherState::new();
        let mut stack = ActivityStack::new();
        let res = launcher
            .bootstrap_launch_mode(&LaunchMode::MiniLauncher, &registry, &mut stack)
            .expect("bootstrap mini launcher");
        assert_eq!(
            res,
            LaunchBootstrapResult::MiniLauncher {
                activity_id: 1,
                app_count: 2
            }
        );
        assert_eq!(launcher.apps().len(), 2);

        launcher.set_search_query("calc");
        let filtered = launcher.filtered_apps();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].package_name, "com.zydra.calc");

        let intent = launcher.launch_intent_at(0).expect("launch intent");
        assert_eq!(intent.package.as_deref(), Some("com.zydra.calc"));
    }

    #[test]
    fn activity_stack_flags_and_looper_cancellation() {
        let mut stack = ActivityStack::new();
        let a_id = stack
            .start_activity(Intent::explicit("com.app", ".A"))
            .expect("start A");
        let _b_id = stack
            .start_activity(Intent::explicit("com.app", ".B"))
            .expect("start B");
        let _c_id = stack
            .start_activity(
                Intent::explicit("com.app", ".C").add_flags(FLAG_ACTIVITY_NO_HISTORY),
            )
            .expect("start C");
        assert_eq!(stack.depth(), 3);

        // Starting D destroys NO_HISTORY activity C instead of keeping it on the stack
        let d_id = stack
            .start_activity(Intent::explicit("com.app", ".D"))
            .expect("start D");
        assert_eq!(stack.depth(), 3);
        assert_eq!(stack.current_resumed().unwrap().id, d_id);

        // SINGLE_TOP reuses D without pushing a duplicate
        let d_again = stack
            .start_activity(
                Intent::explicit("com.app", ".D")
                    .add_flags(FLAG_ACTIVITY_SINGLE_TOP)
                    .put_extra_int("refresh", 1),
            )
            .expect("single top D");
        assert_eq!(d_again, d_id);
        assert_eq!(stack.depth(), 3);

        // CLEAR_TOP returns to A and destroys B & D
        let a_again = stack
            .start_activity(Intent::explicit("com.app", ".A").add_flags(FLAG_ACTIVITY_CLEAR_TOP))
            .expect("clear top A");
        assert_eq!(a_again, a_id);
        assert_eq!(stack.depth(), 1);

        // Looper remove_messages cancels queued items cleanly
        let looper = Looper::new_shared();
        let seen = Arc::new(Mutex::new(Vec::<i32>::new()));
        let seen_c = Arc::clone(&seen);
        let handler = looper.create_handler(Arc::new(move |m| seen_c.lock().push(m.what)));
        handler.send_empty_message_delayed(10, 5);
        handler.send_empty_message_delayed(20, 5);
        handler.send_empty_message_delayed(10, 10);
        assert_eq!(handler.remove_messages(10), 2);
        assert_eq!(looper.dispatch_all(), 1);
        assert_eq!(*seen.lock(), vec![20]);
    }
}
