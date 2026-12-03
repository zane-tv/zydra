//! Per-instance jailed HTTP cookie jar modeled after `android.webkit.CookieManager`.

use std::collections::BTreeMap;

/// HTTP cookie stored inside an instance's jailed cookie jar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<String>,
}

impl WebCookie {
    pub fn new(
        name: impl Into<String>,
        value: impl Into<String>,
        domain: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            domain: domain.into().to_ascii_lowercase(),
            path: "/".to_string(),
            secure: false,
            http_only: false,
            same_site: None,
        }
    }

    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        let path = path.into();
        self.path = if path.is_empty() { "/".into() } else { path };
        self
    }

    pub fn with_secure(mut self, secure: bool) -> Self {
        self.secure = secure;
        self
    }

    pub fn with_http_only(mut self, http_only: bool) -> Self {
        self.http_only = http_only;
        self
    }

    /// Parse a `Set-Cookie` style header (e.g. `sid=abc123; Path=/; Secure; HttpOnly`)
    /// relative to a default `origin_domain`.
    pub fn parse_set_cookie(header: &str, origin_domain: &str) -> Option<Self> {
        let mut parts = header.split(';');
        let first = parts.next()?.trim();
        let (name, value) = first.split_once('=')?;
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let mut cookie = Self::new(name, value.trim(), origin_domain);

        for attr in parts {
            let attr = attr.trim();
            if attr.is_empty() {
                continue;
            }
            if let Some((k, v)) = attr.split_once('=') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim();
                match key.as_str() {
                    "domain" if !val.is_empty() => {
                        let lower = val.to_ascii_lowercase();
                        cookie.domain = if lower.starts_with('.') {
                            lower
                        } else {
                            format!(".{lower}")
                        };
                    }
                    "path" if !val.is_empty() => cookie.path = val.to_string(),
                    "samesite" => cookie.same_site = Some(val.to_string()),
                    _ => {}
                }
            } else {
                match attr.to_ascii_lowercase().as_str() {
                    "secure" => cookie.secure = true,
                    "httponly" => cookie.http_only = true,
                    _ => {}
                }
            }
        }
        Some(cookie)
    }

    /// Check whether this cookie should be sent for `(scheme, host, path)`.
    pub fn matches(&self, scheme: &str, host: &str, path: &str) -> bool {
        if self.secure && !scheme.eq_ignore_ascii_case("https") {
            return false;
        }
        let host = host.to_ascii_lowercase();
        let domain = self.domain.trim_start_matches('.');
        let domain_matches = if self.domain.starts_with('.') {
            host == domain || host.ends_with(&format!(".{domain}"))
        } else {
            host == domain
        };
        if !domain_matches {
            return false;
        }

        let norm_path = if path.is_empty() { "/" } else { path };
        if self.path == "/" {
            true
        } else {
            norm_path == self.path
                || norm_path.starts_with(&format!("{}/", self.path.trim_end_matches('/')))
        }
    }
}

pub(crate) fn parse_http_url(url: &str) -> Option<(&str, &str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let (authority, path_and_query) = match rest.find(['/', '?', '#']) {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let host_port = authority.rsplit_once('@').map(|(_, hp)| hp).unwrap_or(authority);
    let host = host_port.split(':').next()?;
    if host.is_empty() {
        return None;
    }
    let path = path_and_query.split(['?', '#']).next().unwrap_or("/");
    let path = if path.is_empty() { "/" } else { path };
    Some((scheme, host, path))
}

/// Jailed cookie store isolated to a single virtual Android instance.
#[derive(Debug, Clone, Default)]
pub struct CookieJar {
    /// Keyed by `(normalized_domain, path, cookie_name)` for deterministic lookup and replacement.
    cookies: BTreeMap<(String, String, String), WebCookie>,
}

impl CookieJar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_cookie(&mut self, mut cookie: WebCookie) {
        cookie.domain = cookie.domain.to_ascii_lowercase();
        let key = (
            cookie.domain.clone(),
            cookie.path.clone(),
            cookie.name.clone(),
        );
        self.cookies.insert(key, cookie);
    }

    pub fn set_cookie_header(&mut self, url: &str, set_cookie_header: &str) -> bool {
        let Some((_, host, _)) = parse_http_url(url) else {
            return false;
        };
        let Some(cookie) = WebCookie::parse_set_cookie(set_cookie_header, host) else {
            return false;
        };
        self.set_cookie(cookie);
        true
    }

    pub fn cookies_for_url(&self, url: &str) -> Vec<WebCookie> {
        let Some((scheme, host, path)) = parse_http_url(url) else {
            return Vec::new();
        };
        self.cookies
            .values()
            .filter(|c| c.matches(scheme, host, path))
            .cloned()
            .collect()
    }

    pub fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        let matched = self.cookies_for_url(url);
        if matched.is_empty() {
            return None;
        }
        let header = matched
            .into_iter()
            .map(|c| format!("{}={}", c.name, c.value))
            .collect::<Vec<_>>()
            .join("; ");
        Some(header)
    }

    pub fn remove_cookie(&mut self, domain: &str, path: &str, name: &str) -> bool {
        self.cookies
            .remove(&(
                domain.to_ascii_lowercase(),
                path.to_string(),
                name.to_string(),
            ))
            .is_some()
    }

    pub fn all_cookies(&self) -> Vec<WebCookie> {
        self.cookies.values().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.cookies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }

    pub fn clear(&mut self) {
        self.cookies.clear();
    }
}
