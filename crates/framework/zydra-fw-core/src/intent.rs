//! Clean-room `android.content.Intent`, `ComponentName`, and `IntentFilter` resolver.

use crate::bundle::Bundle;
use serde::{Deserialize, Serialize};
use std::fmt;

pub const ACTION_MAIN: &str = "android.intent.action.MAIN";
pub const ACTION_VIEW: &str = "android.intent.action.VIEW";
pub const ACTION_SEND: &str = "android.intent.action.SEND";
pub const ACTION_EDIT: &str = "android.intent.action.EDIT";
pub const ACTION_PICK: &str = "android.intent.action.PICK";
pub const ACTION_DIAL: &str = "android.intent.action.DIAL";
pub const ACTION_BOOT_COMPLETED: &str = "android.intent.action.BOOT_COMPLETED";

pub const CATEGORY_DEFAULT: &str = "android.intent.category.DEFAULT";
pub const CATEGORY_LAUNCHER: &str = "android.intent.category.LAUNCHER";
pub const CATEGORY_BROWSABLE: &str = "android.intent.category.BROWSABLE";
pub const CATEGORY_HOME: &str = "android.intent.category.HOME";

pub const FLAG_ACTIVITY_NEW_TASK: u32 = 0x1000_0000;
pub const FLAG_ACTIVITY_CLEAR_TOP: u32 = 0x0400_0000;
pub const FLAG_ACTIVITY_SINGLE_TOP: u32 = 0x2000_0000;
pub const FLAG_ACTIVITY_CLEAR_TASK: u32 = 0x0000_8000;
pub const FLAG_ACTIVITY_NO_HISTORY: u32 = 0x4000_0000;

/// Fully qualified Android component identifier (`package/class_name`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ComponentName {
    pub package: String,
    pub class_name: String,
}

impl ComponentName {
    /// Creates a [`ComponentName`], expanding leading-dot shorthand class names (e.g. `.MainActivity`).
    pub fn new(package: impl Into<String>, class_name: impl Into<String>) -> Self {
        let package = package.into();
        let raw_class = class_name.into();
        let class_name = if raw_class.starts_with('.') {
            format!("{package}{raw_class}")
        } else if !raw_class.contains('.') && !raw_class.is_empty() {
            format!("{package}.{raw_class}")
        } else {
            raw_class
        };
        Self {
            package,
            class_name,
        }
    }

    /// Formats as `package/.ShortClass` when the class lives under `package`, else `package/class`.
    pub fn flatten_to_short_string(&self) -> String {
        if let Some(suffix) = self.class_name.strip_prefix(&self.package) {
            if suffix.starts_with('.') {
                return format!("{}/{suffix}", self.package);
            }
        }
        format!("{}/{}", self.package, self.class_name)
    }

    /// Parses either `pkg/.MainActivity` or `pkg/com.example.MainActivity`.
    pub fn unflatten_from_string(s: &str) -> Option<Self> {
        let (pkg, cls) = s.split_once('/')?;
        if pkg.is_empty() || cls.is_empty() {
            return None;
        }
        Some(Self::new(pkg, cls))
    }
}

impl fmt::Display for ComponentName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.flatten_to_short_string())
    }
}

/// Clean-room Android `android.content.Intent`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Intent {
    pub action: Option<String>,
    pub component: Option<ComponentName>,
    pub categories: Vec<String>,
    pub data: Option<String>,
    pub mime_type: Option<String>,
    pub package: Option<String>,
    pub flags: u32,
    pub extras: Bundle,
}

impl Intent {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_action(action: impl Into<String>) -> Self {
        Self {
            action: Some(action.into()),
            ..Self::default()
        }
    }

    /// Build an explicit component launch intent.
    pub fn explicit(package: impl Into<String>, class_name: impl Into<String>) -> Self {
        let component = ComponentName::new(package, class_name);
        let package_name = component.package.clone();
        Self {
            component: Some(component),
            package: Some(package_name),
            ..Self::default()
        }
    }

    /// Build a standard `ACTION_MAIN` + `CATEGORY_LAUNCHER` intent targeting a package/activity.
    pub fn main_launcher(package: impl Into<String>, activity: impl Into<String>) -> Self {
        let component = ComponentName::new(package, activity);
        let package_name = component.package.clone();
        Self {
            action: Some(ACTION_MAIN.to_string()),
            component: Some(component),
            categories: vec![CATEGORY_LAUNCHER.to_string()],
            package: Some(package_name),
            flags: FLAG_ACTIVITY_NEW_TASK,
            ..Self::default()
        }
    }

    pub fn set_action(mut self, action: impl Into<String>) -> Self {
        self.action = Some(action.into());
        self
    }

    pub fn set_component(mut self, component: ComponentName) -> Self {
        if self.package.is_none() {
            self.package = Some(component.package.clone());
        }
        self.component = Some(component);
        self
    }

    pub fn add_category(mut self, category: impl Into<String>) -> Self {
        let cat = category.into();
        if !self.categories.iter().any(|c| c == &cat) {
            self.categories.push(cat);
        }
        self
    }

    pub fn set_data(mut self, uri: impl Into<String>) -> Self {
        self.data = Some(uri.into());
        self
    }

    pub fn set_type(mut self, mime_type: impl Into<String>) -> Self {
        self.mime_type = Some(mime_type.into());
        self
    }

    pub fn set_package(mut self, package: impl Into<String>) -> Self {
        self.package = Some(package.into());
        self
    }

    pub fn add_flags(mut self, flags: u32) -> Self {
        self.flags |= flags;
        self
    }

    pub fn has_flag(&self, flag: u32) -> bool {
        (self.flags & flag) != 0
    }

    pub fn with_extras(mut self, extras: Bundle) -> Self {
        self.extras = extras;
        self
    }

    pub fn put_extra_string(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.extras.put_string(key, value);
        self
    }

    pub fn put_extra_int(mut self, key: impl Into<String>, value: i32) -> Self {
        self.extras.put_int(key, value);
        self
    }

    pub fn put_extra_bool(mut self, key: impl Into<String>, value: bool) -> Self {
        self.extras.put_bool(key, value);
        self
    }

    pub fn is_explicit(&self) -> bool {
        self.component.is_some()
    }
}

/// Parsed URI components used during `IntentFilter` data matching.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedUri<'a> {
    scheme: &'a str,
    host: Option<&'a str>,
    path: &'a str,
}

fn parse_uri(raw: &str) -> Option<ParsedUri<'_>> {
    let (scheme, rest) = raw.split_once(':')?;
    if scheme.is_empty() {
        return None;
    }
    if let Some(after_slashes) = rest.strip_prefix("//") {
        let (authority, path) = match after_slashes.find(['/', '?', '#']) {
            Some(idx) => (&after_slashes[..idx], &after_slashes[idx..]),
            None => (after_slashes, ""),
        };
        let host_port = authority
            .rsplit_once('@')
            .map(|(_, hp)| hp)
            .unwrap_or(authority);
        let host = host_port.split(':').next().filter(|h| !h.is_empty());
        let path_only = path.split(['?', '#']).next().unwrap_or("");
        Some(ParsedUri {
            scheme,
            host,
            path: path_only,
        })
    } else {
        let path_only = rest.split(['?', '#']).next().unwrap_or("");
        Some(ParsedUri {
            scheme,
            host: None,
            path: path_only,
        })
    }
}

fn mime_matches(filter_mime: &str, intent_mime: &str) -> bool {
    if filter_mime == "*/*" || filter_mime.eq_ignore_ascii_case(intent_mime) {
        return true;
    }
    if let (Some((ft, fs)), Some((it, is))) =
        (filter_mime.split_once('/'), intent_mime.split_once('/'))
    {
        let type_ok = ft == "*" || ft.eq_ignore_ascii_case(it);
        let sub_ok = fs == "*" || fs.eq_ignore_ascii_case(is);
        return type_ok && sub_ok;
    }
    false
}

/// Clean-room Android `android.content.IntentFilter`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntentFilter {
    pub actions: Vec<String>,
    pub categories: Vec<String>,
    pub data_schemes: Vec<String>,
    pub data_hosts: Vec<String>,
    pub data_path_prefixes: Vec<String>,
    pub mime_types: Vec<String>,
    pub priority: i32,
}

impl IntentFilter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn for_action(action: impl Into<String>) -> Self {
        Self {
            actions: vec![action.into()],
            ..Self::default()
        }
    }

    pub fn launcher() -> Self {
        Self::for_action(ACTION_MAIN).add_category(CATEGORY_LAUNCHER)
    }

    pub fn add_action(mut self, action: impl Into<String>) -> Self {
        let action = action.into();
        if !self.actions.iter().any(|a| a == &action) {
            self.actions.push(action);
        }
        self
    }

    pub fn add_category(mut self, category: impl Into<String>) -> Self {
        let cat = category.into();
        if !self.categories.iter().any(|c| c == &cat) {
            self.categories.push(cat);
        }
        self
    }

    pub fn add_data_scheme(mut self, scheme: impl Into<String>) -> Self {
        let scheme = scheme.into();
        if !self.data_schemes.iter().any(|s| s == &scheme) {
            self.data_schemes.push(scheme);
        }
        self
    }

    pub fn add_data_host(mut self, host: impl Into<String>) -> Self {
        let host = host.into();
        if !self.data_hosts.iter().any(|h| h == &host) {
            self.data_hosts.push(host);
        }
        self
    }

    pub fn add_data_path_prefix(mut self, prefix: impl Into<String>) -> Self {
        let prefix = prefix.into();
        if !self.data_path_prefixes.iter().any(|p| p == &prefix) {
            self.data_path_prefixes.push(prefix);
        }
        self
    }

    pub fn add_mime_type(mut self, mime: impl Into<String>) -> Self {
        let mime = mime.into();
        if !self.mime_types.iter().any(|m| m == &mime) {
            self.mime_types.push(mime);
        }
        self
    }

    pub fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    /// Evaluates whether an implicit [`Intent`] matches this filter.
    pub fn matches(&self, intent: &Intent) -> bool {
        self.match_score(intent).is_some()
    }

    /// Returns a specificity score if the intent matches, or `None` if it does not.
    pub fn match_score(&self, intent: &Intent) -> Option<i32> {
        let mut score = 0;

        // 1. Action test: if intent specifies an action, filter must contain it;
        //    if filter specifies actions and intent has none, fail.
        match &intent.action {
            Some(action) => {
                if !self.actions.iter().any(|a| a == action) {
                    return None;
                }
                score += 100;
            }
            None => {
                if !self.actions.is_empty() {
                    return None;
                }
            }
        }

        // 2. Category test: every category on the intent must appear in the filter.
        for cat in &intent.categories {
            if !self.categories.iter().any(|c| c == cat) {
                return None;
            }
            score += 10;
        }

        // 3. MIME type test
        match (&intent.mime_type, self.mime_types.is_empty()) {
            (Some(_), true) => return None,
            (Some(intent_mime), false) => {
                if !self.mime_types.iter().any(|fm| mime_matches(fm, intent_mime)) {
                    return None;
                }
                score += 50;
            }
            (None, false) => return None,
            (None, true) => {}
        }

        // 4. Data URI test
        let filter_has_data = !self.data_schemes.is_empty()
            || !self.data_hosts.is_empty()
            || !self.data_path_prefixes.is_empty();

        match (&intent.data, filter_has_data) {
            (Some(uri), false) => {
                // Only allowed if URI is content:/file: and filter accepts a MIME type
                let parsed = parse_uri(uri);
                let is_implicit_mime_scheme = parsed
                    .as_ref()
                    .map(|p| matches!(p.scheme, "content" | "file"))
                    .unwrap_or(false);
                if !(is_implicit_mime_scheme && !self.mime_types.is_empty()) {
                    return None;
                }
            }
            (None, true) => return None,
            (Some(uri), true) => {
                let parsed = parse_uri(uri)?;
                if !self.data_schemes.is_empty() {
                    if !self
                        .data_schemes
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case(parsed.scheme))
                    {
                        return None;
                    }
                    score += 200;
                }
                if !self.data_hosts.is_empty() {
                    let host = parsed.host?;
                    let host_ok = self.data_hosts.iter().any(|h| {
                        if let Some(suffix) = h.strip_prefix("*.") {
                            host.eq_ignore_ascii_case(suffix)
                                || host
                                    .to_ascii_lowercase()
                                    .ends_with(&format!(".{}", suffix.to_ascii_lowercase()))
                        } else {
                            h.eq_ignore_ascii_case(host)
                        }
                    });
                    if !host_ok {
                        return None;
                    }
                    score += 300;
                }
                if !self.data_path_prefixes.is_empty() {
                    let longest = self
                        .data_path_prefixes
                        .iter()
                        .filter(|p| parsed.path.starts_with(p.as_str()))
                        .map(|p| p.len())
                        .max()?;
                    score += 400 + (longest as i32);
                }
            }
            (None, false) => {}
        }

        Some(score)
    }
}

/// Resolution result returned by [`IntentResolver`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedComponent {
    pub component: ComponentName,
    pub filter_priority: i32,
    pub match_score: i32,
}

#[derive(Debug, Clone)]
struct FilterEntry {
    component: ComponentName,
    filter: IntentFilter,
}

/// Component & intent-filter resolution table backing `PackageManager`.
#[derive(Debug, Clone, Default)]
pub struct IntentResolver {
    entries: Vec<FilterEntry>,
}

impl IntentResolver {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, component: ComponentName, filter: IntentFilter) {
        self.entries.push(FilterEntry { component, filter });
    }

    pub fn unregister_package(&mut self, package_name: &str) {
        self.entries
            .retain(|entry| entry.component.package != package_name);
    }

    /// Resolve the highest-ranked matching component for an explicit or implicit [`Intent`].
    pub fn resolve(&self, intent: &Intent) -> Option<ResolvedComponent> {
        if let Some(component) = &intent.component {
            return Some(ResolvedComponent {
                component: component.clone(),
                filter_priority: i32::MAX,
                match_score: i32::MAX,
            });
        }
        self.query_intent_activities(intent).into_iter().next()
    }

    /// Query all matching components ordered by `(priority DESC, match_score DESC, component ASC)`.
    pub fn query_intent_activities(&self, intent: &Intent) -> Vec<ResolvedComponent> {
        if let Some(component) = &intent.component {
            return vec![ResolvedComponent {
                component: component.clone(),
                filter_priority: i32::MAX,
                match_score: i32::MAX,
            }];
        }

        let mut matches = Vec::new();
        for entry in &self.entries {
            if let Some(pkg) = &intent.package {
                if &entry.component.package != pkg {
                    continue;
                }
            }
            if let Some(score) = entry.filter.match_score(intent) {
                matches.push(ResolvedComponent {
                    component: entry.component.clone(),
                    filter_priority: entry.filter.priority,
                    match_score: score,
                });
            }
        }

        matches.sort_by(|a, b| {
            b.filter_priority
                .cmp(&a.filter_priority)
                .then_with(|| b.match_score.cmp(&a.match_score))
                .then_with(|| a.component.cmp(&b.component))
        });
        matches.dedup_by(|a, b| a.component == b.component);
        matches
    }
}
