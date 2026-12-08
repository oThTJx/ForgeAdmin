//! Route documentation and named-route metadata. Not a matcher.

use forge_contracts::web::RouteDoc;
use http::Method;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Immutable metadata collected beside the native Axum route tree.
#[derive(Debug, Clone, Default)]
pub struct RouteCatalog {
    /// `METHOD path` → operation doc.
    docs: BTreeMap<String, RouteDoc>,
    /// Reverse-URL name → path pattern.
    named: BTreeMap<String, Arc<str>>,
    /// `METHOD path` entries present on the contributed router (for OpenAPI checks).
    routes: BTreeMap<String, Method>,
}

impl RouteCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn doc(mut self, doc: RouteDoc) -> Self {
        let method = Method::from_bytes(doc.method.as_bytes()).unwrap_or(Method::GET);
        let key = format!("{} {}", method, doc.path);
        self.routes.insert(key.clone(), method);
        self.docs.insert(doc.key(), doc);
        self
    }

    pub fn named(mut self, name: impl Into<String>, method: Method, path: impl AsRef<str>) -> Self {
        let path = path.as_ref();
        let key = format!("{method} {path}");
        self.routes.insert(key, method);
        self.named.insert(name.into(), Arc::from(path));
        self
    }

    pub fn route(mut self, method: Method, path: impl AsRef<str>) -> Self {
        let path = path.as_ref();
        self.routes.insert(format!("{method} {path}"), method);
        self
    }

    pub fn merge(&mut self, other: Self) {
        self.docs.extend(other.docs);
        self.named.extend(other.named);
        self.routes.extend(other.routes);
    }

    pub fn docs(&self) -> &BTreeMap<String, RouteDoc> {
        &self.docs
    }

    pub fn named_routes(&self) -> &BTreeMap<String, Arc<str>> {
        &self.named
    }

    pub fn routes(&self) -> &BTreeMap<String, Method> {
        &self.routes
    }
}
