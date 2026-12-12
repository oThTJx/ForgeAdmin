//! Browser WebSocket Origin checks (same-origin by default).

use crate::error::{WebError, WebResult};
use http::{HeaderValue, Uri};
use std::collections::BTreeSet;

/// Allowed browser Origins for WebSocket upgrades.
#[derive(Debug, Clone)]
pub struct OriginPolicy {
    mode: Mode,
}

#[derive(Debug, Clone)]
enum Mode {
    SameOrigin,
    AllowList(BTreeSet<String>),
}

impl OriginPolicy {
    pub fn same_origin() -> Self {
        Self {
            mode: Mode::SameOrigin,
        }
    }

    pub fn allow(origins: impl IntoIterator<Item = String>) -> WebResult<Self> {
        let mut set = BTreeSet::new();
        for raw in origins {
            let normalized = normalize_origin(&raw)?;
            set.insert(normalized);
        }
        if set.is_empty() {
            return Err(WebError::BadRequest(
                "FORGE_WS_ALLOWED_ORIGINS must list at least one absolute origin".into(),
            ));
        }
        Ok(Self {
            mode: Mode::AllowList(set),
        })
    }

    pub fn check(&self, origin: Option<&HeaderValue>, host: Option<&HeaderValue>) -> WebResult<()> {
        let Some(origin) = origin else {
            return Err(WebError::Forbidden("missing Origin".into()));
        };
        let origin = origin
            .to_str()
            .map_err(|_| WebError::Forbidden("invalid Origin".into()))?;
        let origin = normalize_origin(origin)?;
        match &self.mode {
            Mode::SameOrigin => {
                let host = host
                    .ok_or_else(|| WebError::Forbidden("missing Host".into()))?
                    .to_str()
                    .map_err(|_| WebError::Forbidden("invalid Host".into()))?;
                let host = normalize_host(host);
                let origin_authority = origin_authority(&origin)?;
                if origin_authority == host {
                    Ok(())
                } else {
                    Err(WebError::Forbidden("origin mismatch".into()))
                }
            }
            Mode::AllowList(list) => {
                if list.contains(&origin) {
                    Ok(())
                } else {
                    Err(WebError::Forbidden("origin not allowed".into()))
                }
            }
        }
    }
}

fn normalize_origin(raw: &str) -> WebResult<String> {
    let trimmed = raw.trim();
    if trimmed.contains('?') || trimmed.contains('#') {
        return Err(WebError::BadRequest(format!(
            "origin must not include a query or fragment: {raw}"
        )));
    }
    let uri: Uri = trimmed
        .parse()
        .map_err(|_| WebError::BadRequest(format!("invalid origin: {raw}")))?;
    let scheme = uri
        .scheme_str()
        .ok_or_else(|| WebError::BadRequest(format!("origin missing scheme: {raw}")))?;
    let authority = uri
        .authority()
        .ok_or_else(|| WebError::BadRequest(format!("origin missing authority: {raw}")))?;
    if authority.as_str().contains('@') {
        return Err(WebError::BadRequest(format!(
            "origin must not contain userinfo: {raw}"
        )));
    }
    if uri.path() != "/" && !uri.path().is_empty() {
        return Err(WebError::BadRequest(format!(
            "origin must not include a path: {raw}"
        )));
    }
    Ok(format!(
        "{}://{}",
        scheme.to_ascii_lowercase(),
        authority.as_str().to_ascii_lowercase()
    ))
}

fn origin_authority(origin: &str) -> WebResult<String> {
    let uri: Uri = origin
        .parse()
        .map_err(|_| WebError::Forbidden("invalid origin".into()))?;
    let authority = uri
        .authority()
        .ok_or_else(|| WebError::Forbidden("invalid origin".into()))?;
    Ok(normalize_host(authority.as_str()))
}

fn normalize_host(raw: &str) -> String {
    raw.trim()
        .trim_matches(|c| c == '[' || c == ']')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}
