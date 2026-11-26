use crate::handler::ErasedHandler;
use crate::request::Method;
use crate::response::WebResponse;
use crate::RequestEnv;
use crate::WebError;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone)]
pub struct Route {
    pub method: Method,
    pub pattern: &'static str,
    pub handler: Arc<dyn ErasedHandler>,
}

#[derive(Default, Clone)]
pub struct Router {
    routes: Vec<Route>,
}

impl Router {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn route(mut self, method: Method, pattern: &'static str, handler: Arc<dyn ErasedHandler>) -> Self {
        self.routes.push(Route {
            method,
            pattern,
            handler,
        });
        self
    }

    pub fn get(self, pattern: &'static str, handler: Arc<dyn ErasedHandler>) -> Self {
        self.route(Method::GET, pattern, handler)
    }

    pub fn post(self, pattern: &'static str, handler: Arc<dyn ErasedHandler>) -> Self {
        self.route(Method::POST, pattern, handler)
    }

    pub fn merge(mut self, other: Router) -> Self {
        self.routes.extend(other.routes);
        self
    }

    pub async fn dispatch(&self, env: &mut RequestEnv) -> WebResponse {
        let path = env.parts.uri.path();
        for route in &self.routes {
            if route.method != env.parts.method {
                continue;
            }
            if let Some(params) = match_path(route.pattern, path) {
                env.parts.path_params = params;
                return route.handler.call(env).await;
            }
        }
        WebResponse::from_error(&WebError::NotFound)
    }
}

fn match_path(pattern: &str, path: &str) -> Option<HashMap<String, String>> {
    let pat: Vec<&str> = pattern.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    let seg: Vec<&str> = path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    if pat.len() != seg.len() {
        // allow empty both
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
