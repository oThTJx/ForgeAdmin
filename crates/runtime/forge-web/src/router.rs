use crate::handler::ErasedHandler;
use crate::metrics::Metrics;
use crate::middleware::{Middleware, Next};
use crate::request::Method;
use crate::response::{ResponseBody, WebResponse};
use crate::RequestEnv;
use crate::WebError;
use forge_contracts::web::RouteDoc;
use http::{HeaderValue, StatusCode};
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone)]
pub struct Route {
    /// Optional reverse-URL name (`resource.action`). Matching ignores names.
    pub name: Option<String>,
    pub method: Method,
    /// Owned so Admin can mount `/admin/{resource}` dynamically (no `'static` leak).
    pub pattern: Arc<str>,
    pub handler: Arc<dyn ErasedHandler>,
}

#[derive(Default, Clone)]
pub struct Router {
    routes: Vec<Route>,
    /// Operation docs attached via [`Router::documented_route`], keyed by `METHOD path`.
    route_docs: BTreeMap<String, RouteDoc>,
    middleware: Vec<Arc<dyn Middleware>>,
    /// When set, every dispatch (including 404/405) is recorded.
    metrics: Option<Arc<Metrics>>,
}

impl Router {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record request counts/histograms for this router (top-level only; nest
    /// flattens routes into it).
    pub fn with_metrics(mut self, metrics: Arc<Metrics>) -> Self {
        self.metrics = Some(metrics);
        self
    }

    pub fn route(
        mut self,
        method: Method,
        pattern: impl AsRef<str>,
        handler: Arc<dyn ErasedHandler>,
    ) -> Self {
        self.routes.push(Route {
            name: None,
            method,
            pattern: Arc::from(pattern.as_ref()),
            handler,
        });
        self
    }

    /// Register a route with a reverse-URL name. Matching order is unchanged.
    pub fn named(
        mut self,
        name: impl Into<String>,
        method: Method,
        pattern: impl AsRef<str>,
        handler: Arc<dyn ErasedHandler>,
    ) -> Self {
        self.routes.push(Route {
            name: Some(name.into()),
            method,
            pattern: Arc::from(pattern.as_ref()),
            handler,
        });
        self
    }

    /// Register a route together with its [`RouteDoc`] metadata.
    pub fn documented_route(mut self, doc: RouteDoc, handler: Arc<dyn ErasedHandler>) -> Self {
        let method = Method::from_bytes(doc.method.as_bytes()).unwrap_or(Method::GET);
        let pattern = doc.path.clone();
        self.route_docs.insert(doc.key(), doc);
        self.route(method, pattern, handler)
    }

    pub fn route_docs(&self) -> &BTreeMap<String, RouteDoc> {
        &self.route_docs
    }

    pub fn get(self, pattern: impl AsRef<str>, handler: Arc<dyn ErasedHandler>) -> Self {
        self.route(Method::GET, pattern, handler)
    }

    pub fn post(self, pattern: impl AsRef<str>, handler: Arc<dyn ErasedHandler>) -> Self {
        self.route(Method::POST, pattern, handler)
    }

    pub fn put(self, pattern: impl AsRef<str>, handler: Arc<dyn ErasedHandler>) -> Self {
        self.route(Method::PUT, pattern, handler)
    }

    pub fn patch(self, pattern: impl AsRef<str>, handler: Arc<dyn ErasedHandler>) -> Self {
        self.route(Method::PATCH, pattern, handler)
    }

    pub fn delete(self, pattern: impl AsRef<str>, handler: Arc<dyn ErasedHandler>) -> Self {
        self.route(Method::DELETE, pattern, handler)
    }

    pub fn merge(mut self, other: Router) -> Self {
        self.routes.extend(other.routes);
        for (k, v) in other.route_docs {
            self.route_docs.insert(k, v);
        }
        self.middleware.extend(other.middleware);
        self
    }

    /// Mount `child` under `prefix`. Child middleware runs **inside** parent layers (ADR-021).
    ///
    /// Patterns are joined at registration (`/auth` + `/me` → `/auth/me`). Prefix and child
    /// patterns should be absolute-ish path fragments (`/…`); empty segments are collapsed.
    pub fn nest(mut self, prefix: impl AsRef<str>, child: Router) -> Self {
        let child_layers = child.middleware;
        for route in child.routes {
            let pattern = join_path(prefix.as_ref(), route.pattern.as_ref());
            let handler = if child_layers.is_empty() {
                route.handler
            } else {
                Arc::new(LayeredHandler {
                    layers: child_layers.clone(),
                    inner: route.handler,
                }) as Arc<dyn ErasedHandler>
            };
            self.routes.push(Route {
                name: route.name,
                method: route.method,
                pattern,
                handler,
            });
        }
        for (_key, mut doc) in child.route_docs {
            doc.path = join_path(prefix.as_ref(), &doc.path).to_string();
            self.route_docs.insert(doc.key(), doc);
        }
        self
    }

    /// Append a middleware layer (outermost first).
    pub fn layer(mut self, mw: Arc<dyn Middleware>) -> Self {
        self.middleware.push(mw);
        self
    }

    pub fn routes(&self) -> &[Route] {
        &self.routes
    }

    /// Run a matched route through the router's middleware stack.
    pub async fn dispatch_matched(&self, route: &Route, env: &mut RequestEnv) -> WebResponse {
        self.dispatch_handler(route.handler.clone(), env, route.pattern.as_ref())
            .await
    }

    /// Run a synthetic handler (404/405 fallback) through the same middleware
    /// stack and metrics path as a matched route.
    pub async fn dispatch_handler(
        &self,
        handler: Arc<dyn ErasedHandler>,
        env: &mut RequestEnv,
        pattern: &str,
    ) -> WebResponse {
        let started = Instant::now();
        if let Some(m) = self.metrics.as_ref() {
            m.request_started();
        }
        let method = env.parts.method.as_str().to_string();
        let next = Next {
            layers: &self.middleware,
            index: 0,
            handler: handler.as_ref(),
        };
        let response = next.run(env).await;
        if let Some(m) = self.metrics.as_ref() {
            m.request_finished(
                &method,
                pattern,
                response.status.as_u16(),
                started.elapsed(),
            );
        }
        response
    }

    pub async fn dispatch(&self, env: &mut RequestEnv) -> WebResponse {
        let path = env.parts.uri.path();
        let mut allowed: Vec<Method> = Vec::new();

        // Static segments win over `{param}` segments regardless of registration
        // order: `/users/me` must not be shadowed by `/users/{id}`.
        for static_pass in [true, false] {
            for route in &self.routes {
                if has_params(&route.pattern) == static_pass {
                    continue;
                }
                let Some(params) = match_path(&route.pattern, path) else {
                    continue;
                };
                if route.method == env.parts.method {
                    env.parts.path_params = params;
                    let started = Instant::now();
                    if let Some(m) = self.metrics.as_ref() {
                        m.request_started();
                    }
                    let method = route.method.as_str().to_string();
                    let pattern = route.pattern.clone();
                    let next = Next {
                        layers: &self.middleware,
                        index: 0,
                        handler: route.handler.as_ref(),
                    };
                    let response = next.run(env).await;
                    if let Some(m) = self.metrics.as_ref() {
                        m.request_finished(
                            &method,
                            &pattern,
                            response.status.as_u16(),
                            started.elapsed(),
                        );
                    }
                    return response;
                }
                if !allowed.contains(&route.method) {
                    allowed.push(route.method.clone());
                }
            }
        }

        // OPTIONS preflight (ADR-018): path exists under another method → run middleware
        // so CorsMiddleware can short-circuit before NotFound / 405.
        if env.parts.method == Method::OPTIONS && !allowed.is_empty() {
            let candidate = self
                .routes
                .iter()
                .find(|r| !has_params(&r.pattern) && match_path(&r.pattern, path).is_some())
                .or_else(|| {
                    self.routes
                        .iter()
                        .find(|r| match_path(&r.pattern, path).is_some())
                });
            if let Some(route) = candidate {
                if let Some(params) = match_path(&route.pattern, path) {
                    env.parts.path_params = params;
                }
            }
            let pattern = candidate
                .map(|r| r.pattern.to_string())
                .unwrap_or_else(|| UNMATCHED.to_string());
            let started = Instant::now();
            if let Some(m) = self.metrics.as_ref() {
                m.request_started();
            }
            let next = Next {
                layers: &self.middleware,
                index: 0,
                handler: &OPTIONS_FALLBACK,
            };
            let mut response = next.run(env).await;
            attach_allow(&mut response, &allowed);
            if let Some(m) = self.metrics.as_ref() {
                m.request_finished(
                    "OPTIONS",
                    &pattern,
                    response.status.as_u16(),
                    started.elapsed(),
                );
            }
            return response;
        }

        // ADR-026: path matched other methods → 405 + Allow.
        if !allowed.is_empty() {
            let started = Instant::now();
            let response = method_not_allowed_response(&allowed);
            if let Some(m) = self.metrics.as_ref() {
                m.request_started();
                m.request_finished(
                    env.parts.method.as_str(),
                    UNMATCHED,
                    response.status.as_u16(),
                    started.elapsed(),
                );
            }
            return response;
        }

        let started = Instant::now();
        let response = WebResponse::from_error(&WebError::NotFound);
        if let Some(m) = self.metrics.as_ref() {
            m.request_started();
            m.request_finished(
                env.parts.method.as_str(),
                UNMATCHED,
                response.status.as_u16(),
                started.elapsed(),
            );
        }
        response
    }
}

const UNMATCHED: &str = "(unmatched)";

fn has_params(pattern: &str) -> bool {
    pattern.contains('{')
}

fn method_not_allowed_response(allowed: &[Method]) -> WebResponse {
    let mut response = WebResponse::from_error(&WebError::MethodNotAllowed);
    attach_allow(&mut response, allowed);
    response
}

fn attach_allow(response: &mut WebResponse, allowed: &[Method]) {
    let allow = allowed
        .iter()
        .map(|m| m.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if let Ok(value) = HeaderValue::from_str(&allow) {
        response.headers.insert(http::header::ALLOW, value);
    }
}

/// Runs a middleware stack then an inner handler (used by [`Router::nest`]).
struct LayeredHandler {
    layers: Vec<Arc<dyn Middleware>>,
    inner: Arc<dyn ErasedHandler>,
}

impl ErasedHandler for LayeredHandler {
    fn call<'a>(
        &'a self,
        env: &'a mut RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResponse> + Send + 'a>> {
        Box::pin(async move {
            let next = Next {
                layers: &self.layers,
                index: 0,
                handler: self.inner.as_ref(),
            };
            next.run(env).await
        })
    }
}

/// Fallback when OPTIONS reaches the handler (no CorsMiddleware short-circuit).
struct OptionsFallback;

impl ErasedHandler for OptionsFallback {
    fn call<'a>(
        &'a self,
        _env: &'a mut RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResponse> + Send + 'a>> {
        Box::pin(async move {
            WebResponse {
                status: StatusCode::METHOD_NOT_ALLOWED,
                headers: Default::default(),
                body: ResponseBody::Empty,
            }
        })
    }
}

static OPTIONS_FALLBACK: OptionsFallback = OptionsFallback;

fn join_path(prefix: &str, child: &str) -> Arc<str> {
    let p = prefix.trim_matches('/');
    let c = child.trim_matches('/');
    let joined = if p.is_empty() && c.is_empty() {
        "/".to_string()
    } else if p.is_empty() {
        format!("/{c}")
    } else if c.is_empty() {
        format!("/{p}")
    } else {
        format!("/{p}/{c}")
    };
    Arc::from(joined)
}

fn match_path(pattern: &str, path: &str) -> Option<HashMap<String, String>> {
    let pat: Vec<&str> = pattern
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let seg: Vec<&str> = path
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if pat.len() != seg.len() {
        if pat.is_empty() && seg.is_empty() {
            return Some(HashMap::new());
        }
        return None;
    }
    let mut params = HashMap::new();
    for (p, s) in pat.iter().zip(seg.iter()) {
        if let Some(name) = p.strip_prefix('{').and_then(|x| x.strip_suffix('}')) {
            params.insert(name.to_string(), (*s).to_string());
        } else if *p != *s {
            return None;
        }
    }
    Some(params)
}

#[cfg(test)]
mod join_tests {
    use super::join_path;

    #[test]
    fn joins_prefix_and_child() {
        assert_eq!(join_path("/auth", "/me").as_ref(), "/auth/me");
        assert_eq!(join_path("/api/", "items/{id}").as_ref(), "/api/items/{id}");
        assert_eq!(join_path("/", "/health").as_ref(), "/health");
    }
}
