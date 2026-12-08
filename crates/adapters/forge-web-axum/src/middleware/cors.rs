use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use http::{HeaderValue, Method, StatusCode};

#[derive(Clone, Debug)]
pub struct CorsConfig {
    pub allow_origin: String,
    pub allow_origins: Vec<String>,
    pub allow_methods: String,
    pub allow_headers: String,
    pub max_age_secs: u32,
}

impl Default for CorsConfig {
    fn default() -> Self {
        Self {
            allow_origin: String::new(),
            allow_origins: Vec::new(),
            allow_methods: "GET, POST, PUT, PATCH, DELETE, OPTIONS".into(),
            allow_headers: "authorization, content-type, x-request-id".into(),
            max_age_secs: 600,
        }
    }
}

impl CorsConfig {
    pub fn allow_origin(mut self, origin: impl Into<String>) -> Self {
        let origin = origin.into();
        assert!(
            origin != "*",
            "wildcard Access-Control-Allow-Origin is forbidden for Forge Admin APIs"
        );
        self.allow_origin = origin;
        self
    }

    pub fn allow_origins(mut self, origins: impl IntoIterator<Item = String>) -> Self {
        let list: Vec<String> = origins
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        assert!(
            list.iter().all(|o| o != "*"),
            "wildcard Access-Control-Allow-Origin is forbidden for Forge Admin APIs"
        );
        self.allow_origins = list;
        self
    }

    fn enabled(&self) -> bool {
        !self.allow_origin.is_empty() || !self.allow_origins.is_empty()
    }

    fn resolve_origin(&self, request_origin: Option<&str>) -> Option<String> {
        if !self.allow_origins.is_empty() {
            let req = request_origin?;
            return self
                .allow_origins
                .iter()
                .find(|o| o.as_str() == req)
                .cloned();
        }
        if self.allow_origin.is_empty() {
            None
        } else {
            Some(self.allow_origin.clone())
        }
    }

    fn apply(&self, response: &mut Response, request_origin: Option<&str>) {
        let Some(origin) = self.resolve_origin(request_origin) else {
            return;
        };
        let headers = response.headers_mut();
        if let Ok(v) = HeaderValue::from_str(&origin) {
            headers.insert(http::header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
        }
        if let Ok(v) = HeaderValue::from_str(&self.allow_methods) {
            headers.insert(http::header::ACCESS_CONTROL_ALLOW_METHODS, v);
        }
        if let Ok(v) = HeaderValue::from_str(&self.allow_headers) {
            headers.insert(http::header::ACCESS_CONTROL_ALLOW_HEADERS, v);
        }
        if let Ok(v) = HeaderValue::from_str(&self.max_age_secs.to_string()) {
            headers.insert(http::header::ACCESS_CONTROL_MAX_AGE, v);
        }
    }
}

pub async fn cors_middleware(config: CorsConfig, req: Request, next: Next) -> Response {
    if !config.enabled() {
        return next.run(req).await;
    }
    let request_origin = req
        .headers()
        .get(http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    if req.method() == Method::OPTIONS {
        let mut response = Response::builder()
            .status(StatusCode::NO_CONTENT)
            .body(axum::body::Body::empty())
            .unwrap_or_else(|_| Response::new(axum::body::Body::empty()));
        config.apply(&mut response, request_origin.as_deref());
        return response;
    }
    let mut response = next.run(req).await;
    config.apply(&mut response, request_origin.as_deref());
    response
}
