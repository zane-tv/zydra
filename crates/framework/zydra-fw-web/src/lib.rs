//! Clean-room `android.webkit.WebView` bridge targeting macOS native `WKWebView`.
//!
//! Features:
//! - [`WebViewConfig`] with jailed per-instance `WKWebsiteDataStore` UUID, Android 14 Chrome Mobile UA,
//!   JavaScript/DOM storage controls, and proxy/SSL-bypass metadata
//! - [`WebViewManager`] and [`WebViewSession`] supporting URL/HTML navigation history,
//!   `@JavascriptInterface` registration, JS evaluation queue, and instance-jailed [`CookieJar`]
//! - Safe macOS `objc2-web-kit` availability probe ([`probe_native_webkit`]) and main-thread
//!   [`NativeWkWebViewBridge`] with automatic [`WebViewBackendMode::HeadlessFallback`] off-main-thread.

pub mod config;
pub mod cookies;
pub mod macos;
pub mod session;

pub use config::{
    android14_chrome_user_agent, android14_webview_user_agent, derive_data_store_uuid,
    WebViewConfig, DEFAULT_ANDROID_14_CHROME_VERSION,
};
pub use cookies::{CookieJar, WebCookie};
pub use macos::{probe_native_webkit, NativeWebKitProbe, NativeWkWebViewBridge, WebViewBackendMode};
pub use session::{HistoryEntry, JsEvalRequest, JsInterfaceBinding, WebViewManager, WebViewSession};

#[cfg(test)]
mod tests {
    use super::*;
    use zydra_types::{DeviceIdentity, InstanceId, NetworkProfile, ProxyKind};

    #[test]
    fn android14_user_agent_and_jailed_data_store_uuid() {
        let mut identity = DeviceIdentity::default();
        identity.model = "Pixel 8".into();
        identity.build_id = "AP2A.240905.003".into();

        let mut net = NetworkProfile::default();
        net.proxy_kind = ProxyKind::Http;
        net.proxy_host = Some("127.0.0.1".into());
        net.proxy_port = Some(8888);
        net.ssl_pinning_bypass = true;

        let id_a = InstanceId::from("zyd-alpha001");
        let id_b = InstanceId::from("zyd-bravo002");

        let cfg_a = WebViewConfig::for_instance(id_a.clone(), &identity, &net);
        let cfg_a_repeat = WebViewConfig::for_instance(id_a, &identity, &net);
        let cfg_b = WebViewConfig::for_instance(id_b, &identity, &net);

        assert!(cfg_a.user_agent.contains("Android 14; Pixel 8 Build/AP2A.240905.003; wv"));
        assert!(cfg_a.user_agent.contains("Chrome/"));
        assert!(cfg_a.user_agent.contains("Mobile Safari/537.36"));
        assert_eq!(cfg_a.proxy_url.as_deref(), Some("http://127.0.0.1:8888"));
        assert!(cfg_a.ssl_pinning_bypass);

        // Deterministic UUID per instance, strictly distinct across instances
        assert_eq!(cfg_a.data_store_id, cfg_a_repeat.data_store_id);
        assert_ne!(cfg_a.data_store_id, cfg_b.data_store_id);
        assert_eq!(cfg_a.data_store_id.len(), 36);
    }

    #[test]
    fn navigation_history_url_html_back_and_forward() {
        let manager = WebViewManager::new();
        let id = InstanceId::from("zyd-nav01");
        let sid = manager.create_session(WebViewConfig::new(id)).expect("create session");

        manager.with_session_mut(sid, |s| {
            assert!(!s.can_go_back());
            assert!(!s.can_go_forward());

            s.load_url("https://example.com/login").expect("load 1");
            s.load_url("https://example.com/dashboard").expect("load 2");
            s.load_html(
                "<html><head><title>Inline Preview</title></head><body>Hi</body></html>",
                Some("https://example.com/preview".into()),
            )
            .expect("load html");

            assert_eq!(s.current_title(), Some("Inline Preview"));
            assert_eq!(s.current_url(), Some("https://example.com/preview"));
            assert!(s.can_go_back());
            assert!(!s.can_go_forward());

            let back1 = s.go_back().expect("go back 1");
            assert_eq!(back1.url, "https://example.com/dashboard");
            assert!(s.can_go_forward());

            let back2 = s.go_back().expect("go back 2");
            assert_eq!(back2.url, "https://example.com/login");
            assert!(!s.can_go_back());

            let fwd = s.go_forward().expect("go forward");
            assert_eq!(fwd.url, "https://example.com/dashboard");

            // Loading a new URL truncates forward history
            s.load_url("https://example.com/settings").expect("load 3");
            assert!(!s.can_go_forward());
            assert_eq!(s.history().len(), 3);
            assert_eq!(s.current_url(), Some("https://example.com/settings"));
        });
    }

    #[test]
    fn jailed_cookie_isolation_between_instances() {
        let manager = WebViewManager::new();
        let inst_a = InstanceId::from("zyd-inst-a");
        let inst_b = InstanceId::from("zyd-inst-b");

        let sid_a = manager
            .create_session(WebViewConfig::new(inst_a.clone()))
            .expect("session a");
        let sid_b = manager
            .create_session(WebViewConfig::new(inst_b.clone()))
            .expect("session b");

        manager.with_session(sid_a, |s| {
            assert!(s.set_cookie_header(
                "https://app.zydra.dev/api/v1",
                "session_id=token_A; Domain=.zydra.dev; Path=/; Secure; HttpOnly"
            ));
        });
        manager.with_session(sid_b, |s| {
            assert!(s.set_cookie_header(
                "https://app.zydra.dev/api/v1",
                "session_id=token_B; Domain=.zydra.dev; Path=/; Secure"
            ));
        });

        let header_a = manager
            .with_session(sid_a, |s| s.cookie_header_for_url("https://api.zydra.dev/me"))
            .flatten();
        let header_b = manager
            .with_session(sid_b, |s| s.cookie_header_for_url("https://api.zydra.dev/me"))
            .flatten();

        assert_eq!(header_a.as_deref(), Some("session_id=token_A"));
        assert_eq!(header_b.as_deref(), Some("session_id=token_B"));

        // Secure cookies are withheld on plaintext HTTP URLs
        let http_cookies = manager.cookies_for_instance_url(&inst_a, "http://api.zydra.dev/me");
        assert!(http_cookies.is_empty());

        // Clearing Instance A does not affect Instance B
        manager.clear_instance_cookies(&inst_a);
        assert!(manager
            .cookies_for_instance_url(&inst_a, "https://api.zydra.dev/me")
            .is_empty());
        assert_eq!(
            manager
                .cookies_for_instance_url(&inst_b, "https://api.zydra.dev/me")
                .len(),
            1
        );
    }

    #[test]
    fn javascript_interface_registration_and_eval_queue() {
        let manager = WebViewManager::new();
        let sid = manager
            .create_session(WebViewConfig::new(InstanceId::from("zyd-js01")))
            .expect("session");

        manager.with_session_mut(sid, |s| {
            s.add_javascript_interface("AndroidBridge", vec!["getToken".into(), "log".into()])
                .expect("add interface");
            assert!(s.add_javascript_interface("bad name!", vec![]).is_err());

            let shim = s.build_interface_bridge_script();
            assert!(shim.contains("window.AndroidBridge.getToken"));
            assert!(shim.contains("window.webkit?.messageHandlers?.zydraBridge"));

            let eval_id = s
                .evaluate_javascript("document.title")
                .expect("queue eval");
            assert_eq!(eval_id, 1);
            assert_eq!(s.pending_js_count(), 1);

            let pending = s.drain_pending_js();
            assert_eq!(pending.len(), 1);
            assert_eq!(pending[0].script, "document.title");

            // Disabling JS rejects evaluation
            s.set_javascript_enabled(false);
            assert!(s.evaluate_javascript("1 + 1").is_err());
        });
    }

    #[test]
    fn native_webkit_probe_is_safe_on_background_test_threads() {
        let probe = probe_native_webkit();
        #[cfg(target_os = "macos")]
        {
            assert!(probe.is_macos);
            assert!(probe.wkwebview_class_loaded);
        }
        // Background cargo test worker threads cleanly avoid MainThread-only instantiation
        if !probe.on_main_thread {
            assert_eq!(probe.recommended_mode, WebViewBackendMode::HeadlessFallback);
            let cfg = WebViewConfig::new(InstanceId::from("zyd-probe"));
            let bridge = NativeWkWebViewBridge::try_new_on_current_thread(&cfg)
                .expect("probe bridge should not error off main thread");
            assert!(bridge.is_none());
        }
    }
}
