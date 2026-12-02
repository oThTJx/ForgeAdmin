//! Named-route reverse URL generation.

use crate::router::Router;
use http::Uri;
use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
use std::collections::BTreeMap;
use std::sync::Arc;
use thiserror::Error;

/// Encode set for a single path segment (spaces, `/`, and other reserved chars).
const PATH_SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'/')
    .add(b'%')
    .add(b'\\');

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UrlError {
    #[error("duplicate route name: {0}")]
    DuplicateName(String),
    #[error("unknown route: {0}")]
    UnknownRoute(String),
    #[error("missing route parameter: {0}")]
    MissingParameter(String),
    #[error("unused route parameter: {0}")]
    UnusedParameter(String),
    #[error("route pattern must not contain a query string: {0}")]
    InvalidPattern(String),
    #[error("invalid public base URL")]
    InvalidBaseUrl,
}

/// Immutable reverse-URL map built from named routes on a [`Router`].
#[derive(Debug, Clone)]
pub struct UrlGenerator {
    routes: BTreeMap<String, Arc<str>>,
    base: Option<String>,
}

impl UrlGenerator {
    /// Collect named patterns. Duplicate names and `?` patterns fail immediately.
    pub fn try_from_router(router: &Router) -> Result<Self, UrlError> {
        let mut routes = BTreeMap::new();
        for route in router.routes() {
            let Some(name) = route.name.as_ref() else {
                continue;
            };
            if route.pattern.contains('?') {
                return Err(UrlError::InvalidPattern(route.pattern.to_string()));
            }
            if routes.contains_key(name) {
                return Err(UrlError::DuplicateName(name.clone()));
            }
            routes.insert(name.clone(), Arc::clone(&route.pattern));
        }
        Ok(Self { routes, base: None })
    }

    /// Attach a public base URL (`scheme://authority[/path]`). Trailing slash trimmed once.
    pub fn with_base(mut self, base: &str) -> Result<Self, UrlError> {
        let uri: Uri = base.parse().map_err(|_| UrlError::InvalidBaseUrl)?;
        if uri.scheme().is_none() || uri.authority().is_none() {
            return Err(UrlError::InvalidBaseUrl);
        }
        let mut normalized = uri.to_string();
        if normalized.ends_with('/') {
            normalized.pop();
        }
        self.base = Some(normalized);
        Ok(self)
    }

    /// Build a relative URL beginning with `/`.
    pub fn relative(&self, name: &str, params: &[(&str, &str)]) -> Result<String, UrlError> {
        let pattern = self
            .routes
            .get(name)
            .ok_or_else(|| UrlError::UnknownRoute(name.to_string()))?;
        substitute(pattern, params)
    }

    /// Build an absolute URL using the configured public base.
    pub fn absolute(&self, name: &str, params: &[(&str, &str)]) -> Result<String, UrlError> {
        let base = self.base.as_ref().ok_or(UrlError::InvalidBaseUrl)?;
        let relative = self.relative(name, params)?;
        Ok(format!("{base}{relative}"))
    }
}

fn substitute(pattern: &str, params: &[(&str, &str)]) -> Result<String, UrlError> {
    let mut unused: BTreeMap<&str, &str> = BTreeMap::new();
    for (k, v) in params {
        unused.insert(*k, *v);
    }

    let mut out = String::with_capacity(pattern.len());
    let bytes = pattern.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            let end = pattern[i + 1..]
                .find('}')
                .map(|o| i + 1 + o)
                .ok_or_else(|| UrlError::InvalidPattern(pattern.to_string()))?;
            let key = &pattern[i + 1..end];
            let value = unused
                .remove(key)
                .ok_or_else(|| UrlError::MissingParameter(key.to_string()))?;
            out.push_str(&utf8_percent_encode(value, PATH_SEGMENT).to_string());
            i = end + 1;
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }

    if let Some((key, _)) = unused.iter().next() {
        return Err(UrlError::UnusedParameter((*key).to_string()));
    }

    if !out.starts_with('/') {
        out.insert(0, '/');
    }
    Ok(out)
}
