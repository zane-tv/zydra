//! Per-instance `WebViewSession` and thread-safe `WebViewManager`.

use crate::config::WebViewConfig;
use crate::cookies::{CookieJar, WebCookie};
use crate::macos::{probe_native_webkit, NativeWebKitProbe, WebViewBackendMode};
use parking_lot::RwLock;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use zydra_types::{InstanceId, ZydraError, ZydraResult};

/// Entry in a `WebViewSession` back/forward navigation stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub html: Option<String>,
    pub base_url: Option<String>,
}

/// JavaScript interface exposed to page scripts via `addJavascriptInterface(obj, name)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsInterfaceBinding {
    pub name: String,
    pub methods: Vec<String>,
}

/// Queued JavaScript evaluation request targeting a WebView page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsEvalRequest {
    pub id: u64,
    pub script: String,
    pub completed: bool,
    pub result: Option<String>,
}

fn validate_url(url: &str) -> ZydraResult<()> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(ZydraError::Usage("WebView URL must not be empty".into()));
    }
    let allowed = trimmed.starts_with("https://")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("about:")
        || trimmed.starts_with("data:")
        || trimmed.starts_with("file://")
        || trimmed.starts_with("javascript:");
    if !allowed {
        return Err(ZydraError::Usage(format!(
            "unsupported WebView URL scheme: {trimmed}"
        )));
    }
    Ok(())
}

fn extract_html_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start_tag = lower.find("<title")?;
    let after_open = lower[start_tag..].find('>')? + start_tag + 1;
    let end_tag = lower[after_open..].find("</title>")? + after_open;
    let title = html[after_open..end_tag].trim();
    if title.is_empty() {
        None
    } else {
        Some(title.to_string())
    }
}

/// Clean-room Android `android.webkit.WebView` session with navigation history,
/// JS interface registry, JS evaluation queue, and instance-jailed cookie jar.
pub struct WebViewSession {
    session_id: u64,
    config: WebViewConfig,
    backend_mode: WebViewBackendMode,
    history: Vec<HistoryEntry>,
    history_index: Option<usize>,
    js_interfaces: BTreeMap<String, JsInterfaceBinding>,
    next_eval_id: u64,
    js_eval_queue: VecDeque<JsEvalRequest>,
    js_eval_completed: Vec<JsEvalRequest>,
    cookie_jar: Arc<RwLock<CookieJar>>,
    loading: bool,
    progress: f32,
}

impl WebViewSession {
    pub fn new(
        session_id: u64,
        config: WebViewConfig,
        cookie_jar: Arc<RwLock<CookieJar>>,
        backend_mode: WebViewBackendMode,
    ) -> Self {
        Self {
            session_id,
            config,
            backend_mode,
            history: Vec::new(),
            history_index: None,
            js_interfaces: BTreeMap::new(),
            next_eval_id: 1,
            js_eval_queue: VecDeque::new(),
            js_eval_completed: Vec::new(),
            cookie_jar,
            loading: false,
            progress: 0.0,
        }
    }

    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    pub fn instance_id(&self) -> &InstanceId {
        &self.config.instance_id
    }

    pub fn config(&self) -> &WebViewConfig {
        &self.config
    }

    pub fn backend_mode(&self) -> WebViewBackendMode {
        self.backend_mode
    }

    pub fn user_agent(&self) -> &str {
        &self.config.user_agent
    }

    pub fn set_user_agent(&mut self, user_agent: impl Into<String>) {
        self.config.user_agent = user_agent.into();
    }

    pub fn set_javascript_enabled(&mut self, enabled: bool) {
        self.config.javascript_enabled = enabled;
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn progress(&self) -> f32 {
        self.progress
    }

    fn push_history(&mut self, entry: HistoryEntry) {
        if let Some(idx) = self.history_index {
            // Navigating to a new page drops forward history just like WKWebView/Chromium.
            self.history.truncate(idx + 1);
        }
        self.history.push(entry);
        self.history_index = Some(self.history.len() - 1);
        self.loading = false;
        self.progress = 1.0;
    }

    /// Navigate to `url` (or queue JS evaluation for `javascript:` pseudo-URLs).
    pub fn load_url(&mut self, url: impl Into<String>) -> ZydraResult<()> {
        let url = url.into();
        validate_url(&url)?;
        if let Some(script) = url.strip_prefix("javascript:") {
            let _ = self.evaluate_javascript(script)?;
            return Ok(());
        }
        let title = url.clone();
        self.push_history(HistoryEntry {
            url,
            title,
            html: None,
            base_url: None,
        });
        Ok(())
    }

    /// Load inline HTML document content with an optional `base_url`.
    pub fn load_html(&mut self, html: impl Into<String>, base_url: Option<String>) -> ZydraResult<()> {
        let html = html.into();
        if let Some(ref base) = base_url {
            validate_url(base)?;
        }
        let url = base_url
            .clone()
            .unwrap_or_else(|| "about:blank".to_string());
        let title = extract_html_title(&html).unwrap_or_else(|| url.clone());
        self.push_history(HistoryEntry {
            url,
            title,
            html: Some(html),
            base_url,
        });
        Ok(())
    }

    pub fn can_go_back(&self) -> bool {
        matches!(self.history_index, Some(idx) if idx > 0)
    }

    pub fn can_go_forward(&self) -> bool {
        matches!(self.history_index, Some(idx) if idx + 1 < self.history.len())
    }

    pub fn go_back(&mut self) -> Option<&HistoryEntry> {
        let idx = self.history_index?;
        if idx == 0 {
            return None;
        }
        self.history_index = Some(idx - 1);
        self.history.get(idx - 1)
    }

    pub fn go_forward(&mut self) -> Option<&HistoryEntry> {
        let idx = self.history_index?;
        if idx + 1 >= self.history.len() {
            return None;
        }
        self.history_index = Some(idx + 1);
        self.history.get(idx + 1)
    }

    pub fn reload(&mut self) -> Option<&HistoryEntry> {
        let idx = self.history_index?;
        self.loading = false;
        self.progress = 1.0;
        self.history.get(idx)
    }

    pub fn current_entry(&self) -> Option<&HistoryEntry> {
        let idx = self.history_index?;
        self.history.get(idx)
    }

    pub fn current_url(&self) -> Option<&str> {
        self.current_entry().map(|e| e.url.as_str())
    }

    pub fn current_title(&self) -> Option<&str> {
        self.current_entry().map(|e| e.title.as_str())
    }

    pub fn history(&self) -> &[HistoryEntry] {
        &self.history
    }

    /// Register an Android `@JavascriptInterface` object exposed on `window.<name>`.
    pub fn add_javascript_interface(
        &mut self,
        name: impl Into<String>,
        methods: Vec<String>,
    ) -> ZydraResult<()> {
        let name = name.into();
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        {
            return Err(ZydraError::Usage(format!(
                "invalid JavaScript interface identifier: {name:?}"
            )));
        }
        self.js_interfaces
            .insert(name.clone(), JsInterfaceBinding { name, methods });
        Ok(())
    }

    pub fn remove_javascript_interface(&mut self, name: &str) -> bool {
        self.js_interfaces.remove(name).is_some()
    }

    pub fn javascript_interfaces(&self) -> Vec<&JsInterfaceBinding> {
        self.js_interfaces.values().collect()
    }

    /// Generate a WKUserScript shim that wires registered `@JavascriptInterface` objects
    /// to `window.webkit.messageHandlers.zydraBridge.postMessage(...)`.
    pub fn build_interface_bridge_script(&self) -> String {
        let mut js = String::new();
        for binding in self.js_interfaces.values() {
            js.push_str(&format!("window.{0} = window.{0} || {{}};\n", binding.name));
            for method in &binding.methods {
                js.push_str(&format!(
                    "window.{0}.{1} = function(...args) {{ return window.webkit?.messageHandlers?.zydraBridge?.postMessage({{ iface: {0:?}, method: {1:?}, args }}); }};\n",
                    binding.name, method
                ));
            }
        }
        js
    }

    /// Queue JavaScript code for execution in the page context (`WebView.evaluateJavascript`).
    pub fn evaluate_javascript(&mut self, script: impl Into<String>) -> ZydraResult<u64> {
        if !self.config.javascript_enabled {
            return Err(ZydraError::Sandbox(
                "JavaScript execution is disabled on this WebView".into(),
            ));
        }
        let id = self.next_eval_id;
        self.next_eval_id += 1;
        self.js_eval_queue.push_back(JsEvalRequest {
            id,
            script: script.into(),
            completed: false,
            result: None,
        });
        Ok(id)
    }

    pub fn pending_js_count(&self) -> usize {
        self.js_eval_queue.len()
    }

    pub fn drain_pending_js(&mut self) -> Vec<JsEvalRequest> {
        self.js_eval_queue.drain(..).collect()
    }

    pub fn record_js_result(&mut self, mut req: JsEvalRequest, result: impl Into<String>) {
        req.completed = true;
        req.result = Some(result.into());
        self.js_eval_completed.push(req);
    }

    pub fn completed_js_evals(&self) -> &[JsEvalRequest] {
        &self.js_eval_completed
    }

    // --- Jailed CookieJar delegation ---

    pub fn set_cookie(&self, cookie: WebCookie) {
        self.cookie_jar.write().set_cookie(cookie);
    }

    pub fn set_cookie_header(&self, url: &str, set_cookie_header: &str) -> bool {
        self.cookie_jar
            .write()
            .set_cookie_header(url, set_cookie_header)
    }

    pub fn cookies_for_url(&self, url: &str) -> Vec<WebCookie> {
        self.cookie_jar.read().cookies_for_url(url)
    }

    pub fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        self.cookie_jar.read().cookie_header_for_url(url)
    }

    pub fn clear_cookies(&self) {
        self.cookie_jar.write().clear();
    }
}

/// Thread-safe manager for per-instance jailed `WebViewSession`s and `CookieJar`s.
pub struct WebViewManager {
    next_session_id: AtomicU64,
    sessions: RwLock<BTreeMap<u64, WebViewSession>>,
    instance_cookies: RwLock<BTreeMap<InstanceId, Arc<RwLock<CookieJar>>>>,
}

impl Default for WebViewManager {
    fn default() -> Self {
        Self::new()
    }
}

impl WebViewManager {
    pub fn new() -> Self {
        Self {
            next_session_id: AtomicU64::new(1),
            sessions: RwLock::new(BTreeMap::new()),
            instance_cookies: RwLock::new(BTreeMap::new()),
        }
    }

    /// Probe native macOS `WKWebView` availability & threading status.
    pub fn probe_native_backend(&self) -> NativeWebKitProbe {
        probe_native_webkit()
    }

    fn cookie_jar_for(&self, instance_id: &InstanceId) -> Arc<RwLock<CookieJar>> {
        let mut jars = self.instance_cookies.write();
        jars.entry(instance_id.clone())
            .or_insert_with(|| Arc::new(RwLock::new(CookieJar::new())))
            .clone()
    }

    /// Create a new [`WebViewSession`] bound to `config.instance_id` with an isolated cookie jar.
    pub fn create_session(&self, config: WebViewConfig) -> ZydraResult<u64> {
        let probe = probe_native_webkit();
        let jar = self.cookie_jar_for(&config.instance_id);
        let id = self.next_session_id.fetch_add(1, Ordering::SeqCst);
        let session = WebViewSession::new(id, config, jar, probe.recommended_mode);
        self.sessions.write().insert(id, session);
        Ok(id)
    }

    pub fn destroy_session(&self, session_id: u64) -> bool {
        self.sessions.write().remove(&session_id).is_some()
    }

    /// Destroy all sessions and purge the jailed cookie jar belonging to `instance_id`.
    pub fn destroy_instance(&self, instance_id: &InstanceId) -> usize {
        let mut sessions = self.sessions.write();
        let before = sessions.len();
        sessions.retain(|_, s| s.instance_id() != instance_id);
        let removed = before - sessions.len();
        self.instance_cookies.write().remove(instance_id);
        removed
    }

    pub fn with_session<R>(&self, session_id: u64, f: impl FnOnce(&WebViewSession) -> R) -> Option<R> {
        let guard = self.sessions.read();
        guard.get(&session_id).map(f)
    }

    pub fn with_session_mut<R>(
        &self,
        session_id: u64,
        f: impl FnOnce(&mut WebViewSession) -> R,
    ) -> Option<R> {
        let mut guard = self.sessions.write();
        guard.get_mut(&session_id).map(f)
    }

    pub fn session_count(&self) -> usize {
        self.sessions.read().len()
    }

    pub fn instance_session_ids(&self, instance_id: &InstanceId) -> Vec<u64> {
        self.sessions
            .read()
            .iter()
            .filter_map(|(&id, s)| (s.instance_id() == instance_id).then_some(id))
            .collect()
    }

    pub fn set_instance_cookie(&self, instance_id: &InstanceId, cookie: WebCookie) {
        self.cookie_jar_for(instance_id).write().set_cookie(cookie);
    }

    pub fn cookies_for_instance_url(&self, instance_id: &InstanceId, url: &str) -> Vec<WebCookie> {
        let jars = self.instance_cookies.read();
        jars.get(instance_id)
            .map(|jar| jar.read().cookies_for_url(url))
            .unwrap_or_default()
    }

    pub fn clear_instance_cookies(&self, instance_id: &InstanceId) {
        if let Some(jar) = self.instance_cookies.read().get(instance_id) {
            jar.write().clear();
        }
    }
}
