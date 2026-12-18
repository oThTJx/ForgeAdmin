use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use http::{header, HeaderValue, Method, StatusCode, Uri};
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub struct CorsConfig {
    allowed_origins: BTreeSet<String>,
    pub allow_methods: String,
    pub allow_headers: String,
    pub max_age_secs: u32,
}

impl Default for CorsConfig {
    fn default() -> Self {
        Self {
            allowed_origins: BTreeSet::new(),
            allow_methods: "GET, POST, PUT, PATCH, DELETE, OPTIONS".into(),
            // Tenant is a session binding (POST /admin/session/tenant), never a
            // browser-supplied override header.
            allow_headers:
                "authorization, content-type, idempotency-key, x-request-id, x-forge-return-token, x-forge-tenant-product"
                    .into(),
            max_age_secs: 600,
        }
    }
}

impl CorsConfig {
    pub fn allow_origin(mut self, origin: impl Into<String>) -> Result<Self, String> {
        let origin = origin.into();
        self.allowed_origins.insert(normalize_origin(&origin)?);
        Ok(self)
    }

    pub fn allow_origins(
        mut self,
        origins: impl IntoIterator<Item = String>,
    ) -> Result<Self, String> {
        for origin in origins {
            if origin.trim().is_empty() {
                continue;
            }
            self.allowed_origins.insert(normalize_origin(&origin)?);
        }
        Ok(self)
    }

    fn enabled(&self) -> bool {
        !self.allowed_origins.is_empty()
    }

    fn resolve_origin(&self, request_origin: Option<&str>) -> Option<String> {
        let origin = normalize_origin(request_origin?).ok()?;
        self.allowed_origins.contains(&origin).then_some(origin)
    }

    fn apply(&self, response: &mut Response, request_origin: Option<&str>) {
        let headers = response.headers_mut();
        headers.append(header::VARY, HeaderValue::from_static("Origin"));

        let Some(origin) = self.resolve_origin(request_origin) else {
            return;
        };
        if let Ok(value) = HeaderValue::from_str(&origin) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
        }
        if let Ok(value) = HeaderValue::from_str(&self.allow_methods) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_METHODS, value);
        }
        if let Ok(value) = HeaderValue::from_str(&self.allow_headers) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, value);
        }
        if let Ok(value) = HeaderValue::from_str(&self.max_age_secs.to_string()) {
            headers.insert(header::ACCESS_CONTROL_MAX_AGE, value);
        }
    }
}

pub async fn cors_middleware(config: CorsConfig, req: Request, next: Next) -> Response {
    if !config.enabled() {
        return next.run(req).await;
    }

    let request_origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let preflight = req.method() == Method::OPTIONS
        && req
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);

    if preflight {
        let allowed = request_origin
            .as_deref()
            .and_then(|origin| config.resolve_origin(Some(origin)))
            .is_some();
        let status = if allowed {
            StatusCode::NO_CONTENT
        } else {
            StatusCode::FORBIDDEN
        };
        let mut response = Response::builder()
            .status(status)
            .body(axum::body::Body::empty())
            .unwrap_or_else(|_| Response::new(axum::body::Body::empty()));
        config.apply(&mut response, request_origin.as_deref());
        return response;
    }

    let mut response = next.run(req).await;
    config.apply(&mut response, request_origin.as_deref());
    response
}

fn normalize_origin(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "*" {
        return Err("origin must be a concrete absolute http(s) URL".into());
    }
    if raw.contains('?') || raw.contains('#') {
        return Err(format!(
            "origin must not include a query or fragment: {raw}"
        ));
    }
    let uri: Uri = raw.parse().map_err(|_| format!("invalid origin: {raw}"))?;
    let scheme = uri
        .scheme_str()
        .ok_or_else(|| format!("origin missing scheme: {raw}"))?
        .to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https") {
        return Err(format!("origin scheme must be http or https: {raw}"));
    }
    let authority = uri
        .authority()
        .ok_or_else(|| format!("origin missing authority: {raw}"))?;
    if authority.as_str().contains('@') {
        return Err(format!("origin must not contain userinfo: {raw}"));
    }
    if uri.path() != "/" && !uri.path().is_empty() {
        return Err(format!("origin must not include a path: {raw}"));
    }
    Ok(format!(
        "{}://{}",
        scheme,
        authority.as_str().to_ascii_lowercase()
    ))
}

#[cfg(test)]
mod tests {
    use super::CorsConfig;
    use axum::body::Body;
    use axum::response::Response;

    #[test]
    fn origins_are_normalized_and_deduplicated() {
        let config = CorsConfig::default()
            .allow_origins(vec![
                "https://Admin.Example.com/".into(),
                "https://admin.example.com".into(),
            ])
            .unwrap();
        assert_eq!(
            config
                .resolve_origin(Some("https://admin.example.com"))
                .as_deref(),
            Some("https://admin.example.com")
        );
        assert!(config
            .resolve_origin(Some("https://evil.example.com"))
            .is_none());
    }

    #[test]
    fn unsafe_origin_shapes_are_rejected() {
        assert!(CorsConfig::default().allow_origin("*").is_err());
        assert!(CorsConfig::default()
            .allow_origin("https://example.com/path")
            .is_err());
        assert!(CorsConfig::default()
            .allow_origin("https://user@example.com")
            .is_err());
        assert!(CorsConfig::default()
            .allow_origin("file://example.com")
            .is_err());
    }

    #[test]
    fn vary_is_emitted_even_when_the_origin_is_not_allowed() {
        let config = CorsConfig::default()
            .allow_origin("https://admin.example.com")
            .unwrap();
        let mut response = Response::new(Body::empty());
        config.apply(&mut response, Some("https://evil.example.com"));
        assert_eq!(
            response
                .headers()
                .get_all(http::header::VARY)
                .iter()
                .count(),
            1
        );
        assert!(response
            .headers()
            .get(http::header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none());
    }
}
