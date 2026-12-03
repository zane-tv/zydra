//! macOS native `WKWebView` availability probe and safe `objc2-web-kit` bridge helpers.

use crate::config::WebViewConfig;
use zydra_types::ZydraResult;

/// Active WebView backend mode for a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebViewBackendMode {
    /// Live macOS `WKWebView` attached on the AppKit main thread.
    NativeWkWebView,
    /// Pure-Rust headless state machine fallback (used in headless workers & unit tests).
    HeadlessFallback,
}

/// Diagnostic result of probing macOS native `WKWebView` availability at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeWebKitProbe {
    pub is_macos: bool,
    pub wkwebview_class_loaded: bool,
    pub on_main_thread: bool,
    pub persistent_data_store_supported: bool,
    pub recommended_mode: WebViewBackendMode,
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use objc2::rc::Retained;
    use objc2::{sel, AnyThread, ClassType, MainThreadMarker, MainThreadOnly};
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSURLRequest, NSURL, NSUUID};
    use objc2_web_kit::{WKWebView, WKWebViewConfiguration, WKWebsiteDataStore};
    use zydra_types::ZydraError;

    /// Safely probe WebKit / `WKWebView` availability on macOS without requiring AppKit initialization.
    pub fn probe_native_webkit() -> NativeWebKitProbe {
        let on_main_thread = MainThreadMarker::new().is_some();
        let webview_cls = WKWebView::class();
        let wkwebview_class_loaded = !webview_cls.name().to_bytes().is_empty();
        let persistent_data_store_supported = WKWebsiteDataStore::class()
            .class_method(sel!(dataStoreForIdentifier:))
            .is_some();

        let recommended_mode = if wkwebview_class_loaded && on_main_thread {
            WebViewBackendMode::NativeWkWebView
        } else {
            WebViewBackendMode::HeadlessFallback
        };

        NativeWebKitProbe {
            is_macos: true,
            wkwebview_class_loaded,
            on_main_thread,
            persistent_data_store_supported,
            recommended_mode,
        }
    }

    /// Safe macOS main-thread wrapper around an instance-jailed `WKWebView`.
    ///
    /// Constructible only when running on the macOS AppKit main thread (`MainThreadMarker`);
    /// headless workers and background test threads automatically fall back to
    /// [`WebViewBackendMode::HeadlessFallback`].
    pub struct NativeWkWebViewBridge {
        webview: Retained<WKWebView>,
    }

    impl NativeWkWebViewBridge {
        /// Create a jailed `WKWebView` using the given [`WebViewConfig`] on the macOS main thread.
        pub fn new(config: &WebViewConfig, mtm: MainThreadMarker) -> ZydraResult<Self> {
            unsafe {
                let wk_config = WKWebViewConfiguration::new(mtm);
                let webpage_prefs = wk_config.defaultWebpagePreferences();
                webpage_prefs.setAllowsContentJavaScript(config.javascript_enabled);

                // Jail cookies/localStorage/IndexedDB per instance using WKWebsiteDataStore.
                let data_store = if WKWebsiteDataStore::class()
                    .class_method(sel!(dataStoreForIdentifier:))
                    .is_some()
                {
                    let uuid_str = NSString::from_str(&config.data_store_id);
                    if let Some(ns_uuid) = NSUUID::initWithUUIDString(NSUUID::alloc(), &uuid_str) {
                        WKWebsiteDataStore::dataStoreForIdentifier(&ns_uuid, mtm)
                    } else {
                        WKWebsiteDataStore::nonPersistentDataStore(mtm)
                    }
                } else {
                    WKWebsiteDataStore::nonPersistentDataStore(mtm)
                };
                wk_config.setWebsiteDataStore(&data_store);

                let frame = NSRect::new(
                    NSPoint::new(0.0, 0.0),
                    NSSize::new(config.viewport_width as f64, config.viewport_height as f64),
                );
                let webview =
                    WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &wk_config);
                let ua = NSString::from_str(&config.user_agent);
                webview.setCustomUserAgent(Some(&ua));

                Ok(Self { webview })
            }
        }

        /// Attempt to create a native bridge if currently executing on the macOS main thread.
        /// Safely returns `Ok(None)` on background / headless threads.
        pub fn try_new_on_current_thread(config: &WebViewConfig) -> ZydraResult<Option<Self>> {
            let Some(mtm) = MainThreadMarker::new() else {
                return Ok(None);
            };
            Self::new(config, mtm).map(Some)
        }

        pub fn load_url(&self, url: &str) -> ZydraResult<()> {
            let ns_str = NSString::from_str(url);
            let ns_url = NSURL::URLWithString(&ns_str)
                .ok_or_else(|| ZydraError::Usage(format!("invalid URL for WKWebView: {url}")))?;
            let req = NSURLRequest::requestWithURL(&ns_url);
            unsafe {
                let _ = self.webview.loadRequest(&req);
            }
            Ok(())
        }

        pub fn load_html(&self, html: &str, base_url: Option<&str>) {
            let ns_html = NSString::from_str(html);
            let ns_base = base_url.and_then(|u| NSURL::URLWithString(&NSString::from_str(u)));
            unsafe {
                let _ = self
                    .webview
                    .loadHTMLString_baseURL(&ns_html, ns_base.as_deref());
            }
        }

        pub fn go_back(&self) -> bool {
            unsafe {
                if self.webview.canGoBack() {
                    let _ = self.webview.goBack();
                    true
                } else {
                    false
                }
            }
        }

        pub fn go_forward(&self) -> bool {
            unsafe {
                if self.webview.canGoForward() {
                    let _ = self.webview.goForward();
                    true
                } else {
                    false
                }
            }
        }

        pub fn reload(&self) {
            unsafe {
                let _ = self.webview.reload();
            }
        }

        pub fn custom_user_agent(&self) -> Option<String> {
            unsafe { self.webview.customUserAgent().map(|s| s.to_string()) }
        }

        pub fn set_custom_user_agent(&self, user_agent: &str) {
            let ns_ua = NSString::from_str(user_agent);
            unsafe {
                self.webview.setCustomUserAgent(Some(&ns_ua));
            }
        }

        pub fn raw_webview(&self) -> &WKWebView {
            &self.webview
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::*;

    pub fn probe_native_webkit() -> NativeWebKitProbe {
        NativeWebKitProbe {
            is_macos: false,
            wkwebview_class_loaded: false,
            on_main_thread: false,
            persistent_data_store_supported: false,
            recommended_mode: WebViewBackendMode::HeadlessFallback,
        }
    }

    pub struct NativeWkWebViewBridge;

    impl NativeWkWebViewBridge {
        pub fn try_new_on_current_thread(_config: &WebViewConfig) -> ZydraResult<Option<Self>> {
            Ok(None)
        }
    }
}

pub use platform::{probe_native_webkit, NativeWkWebViewBridge};
