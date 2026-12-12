//! Minimal OpenAPI 3 document builder from [`RouteCatalog`] (ADR-016).
//!
//! Generates path skeletons from registered route metadata; optional operation
//! metadata can be attached. Includes Bearer security + shared error envelope
//! components. Production hosts should use [`OpenApiBuilder::build_checked`].

use crate::catalog::RouteCatalog;
use forge_contracts::web::RouteDoc;
use http::Method;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

#[derive(Debug, Clone)]
pub struct OpenApiInfo {
    pub title: String,
    pub version: String,
    pub description: Option<String>,
}

impl OpenApiInfo {
    pub fn new(title: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            version: version.into(),
            description: None,
        }
    }

    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }
}

#[derive(Debug, Clone, Default)]
pub struct OperationDoc {
    pub summary: Option<String>,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub operation_id: Option<String>,
    /// Required permission when [`Self::bearer_auth`] is set.
    pub permission: Option<String>,
    /// Extra OpenAPI parameter objects (typically `in: query`).
    pub parameters: Vec<Value>,
    /// When true, attach `security: [{ bearerAuth: [] }]`.
    pub bearer_auth: bool,
    /// Extra response status → description (merged with defaults).
    pub responses: BTreeMap<String, String>,
    /// Request body schema name (registered with [`OpenApiBuilder::with_schema`]).
    pub request_schema: Option<String>,
    /// Response status → JSON schema name (registered with [`OpenApiBuilder::with_schema`]).
    pub response_schemas: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum OpenApiError {
    #[error("duplicate route registration: {method} {path}")]
    DuplicateRoute { method: String, path: String },
    #[error("route missing operation metadata: {method} {path}")]
    MissingOperation { method: String, path: String },
    #[error("operation documentation without route: {method} {path}")]
    OrphanOperation { method: String, path: String },
    #[error("operation {method} {path} is missing operation_id")]
    MissingOperationId { method: String, path: String },
    #[error("operation {method} {path} references unregistered schema `{schema}`")]
    UnregisteredSchema {
        method: String,
        path: String,
        schema: String,
    },
    #[error("bearer-auth operation {method} {path} requires a permission declaration")]
    MissingPermission { method: String, path: String },
}

impl OperationDoc {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn summary(mut self, s: impl Into<String>) -> Self {
        self.summary = Some(s.into());
        self
    }

    pub fn description(mut self, s: impl Into<String>) -> Self {
        self.description = Some(s.into());
        self
    }

    pub fn tag(mut self, t: impl Into<String>) -> Self {
        self.tags.push(t.into());
        self
    }

    pub fn operation_id(mut self, id: impl Into<String>) -> Self {
        self.operation_id = Some(id.into());
        self
    }

    pub fn permission(mut self, code: impl Into<String>) -> Self {
        self.permission = Some(code.into());
        self
    }

    pub fn query_param(mut self, name: impl Into<String>, description: impl Into<String>) -> Self {
        self.parameters.push(json!({
            "name": name.into(),
            "in": "query",
            "required": false,
            "description": description.into(),
            "schema": { "type": "string" }
        }));
        self
    }

    /// Canonical list query: page pagination plus search and structured filters/sorters.
    pub fn list_query(self) -> Self {
        self.query_param("pagination[page]", "1-based page number")
            .query_param("pagination[pageSize]", "Page size (bounded)")
            .query_param("q", "Case-insensitive keyword search")
            .query_param("filters[i][field]", "Filter field")
            .query_param("filters[i][operator]", "Filter operator")
            .query_param("filters[i][value]", "Filter value")
            .query_param("sorters[i][field]", "Sort field")
            .query_param("sorters[i][order]", "asc | desc")
    }

    /// Mark operation as requiring Bearer session token.
    pub fn bearer_auth(mut self) -> Self {
        self.bearer_auth = true;
        self
    }

    pub fn response(mut self, status: impl Into<String>, description: impl Into<String>) -> Self {
        self.responses.insert(status.into(), description.into());
        self
    }

    /// Attach a JSON request body referencing a registered schema.
    pub fn json_request(mut self, schema: impl Into<String>) -> Self {
        self.request_schema = Some(schema.into());
        self
    }

    /// Attach a JSON response body referencing a registered schema.
    pub fn json_response(mut self, status: impl Into<String>, schema: impl Into<String>) -> Self {
        self.response_schemas.insert(status.into(), schema.into());
        self
    }

    pub fn from_route_doc(doc: &RouteDoc) -> Self {
        let mut op = Self::new().operation_id(doc.operation_id.clone());
        if let Some(s) = &doc.summary {
            op = op.summary(s.clone());
        }
        if let Some(d) = &doc.description {
            op = op.description(d.clone());
        }
        for tag in &doc.tags {
            op = op.tag(tag.clone());
        }
        if let Some(p) = &doc.permission {
            op = op.permission(p.clone());
        }
        if doc.bearer_auth {
            op = op.bearer_auth();
        }
        if let Some(schema) = &doc.request_schema {
            op = op.json_request(schema.clone());
        }
        for (status, schema) in &doc.response_schemas {
            op = op.json_response(status.clone(), schema.clone());
        }
        op
    }
}

#[derive(Debug, Clone)]
pub struct OpenApiBuilder {
    info: OpenApiInfo,
    /// key: "METHOD path" e.g. "GET /health"
    operations: BTreeMap<String, OperationDoc>,
    schemas: BTreeMap<String, Value>,
    bearer_scheme: bool,
    error_component: bool,
}

impl OpenApiBuilder {
    pub fn new(info: OpenApiInfo) -> Self {
        Self {
            info,
            operations: BTreeMap::new(),
            schemas: BTreeMap::new(),
            bearer_scheme: false,
            error_component: false,
        }
    }

    /// Register a reusable `components.schemas.<name>` entry.
    pub fn with_schema(mut self, name: impl Into<String>, schema: Value) -> Self {
        self.schemas.insert(name.into(), schema);
        self
    }

    /// Register `components.securitySchemes.bearerAuth` (HTTP Bearer).
    pub fn with_bearer_auth(mut self) -> Self {
        self.bearer_scheme = true;
        self
    }

    /// Register `components.schemas.ErrorEnvelope` matching ADR-020 JSON errors.
    pub fn with_error_envelope(mut self) -> Self {
        self.error_component = true;
        self
    }

    pub fn operation(mut self, method: Method, path: impl Into<String>, doc: OperationDoc) -> Self {
        let key = op_key(&method, &path.into());
        self.operations.insert(key, doc);
        self
    }

    pub fn route_doc(self, doc: RouteDoc) -> Self {
        let method = Method::from_bytes(doc.method.as_bytes()).unwrap_or(Method::GET);
        let op = OperationDoc::from_route_doc(&doc);
        self.operation(method, doc.path, op)
    }

    /// Drop optional-surface operations that are not mounted in this profile.
    ///
    /// `build_checked` still fails when a mounted route has no documentation.
    pub fn retain_catalog_routes(mut self, catalog: &RouteCatalog) -> Self {
        let routes: BTreeSet<String> = catalog
            .routes()
            .iter()
            .map(|(raw_key, method)| {
                let path = raw_key
                    .split_once(' ')
                    .map(|(_, path)| path)
                    .unwrap_or(raw_key.as_str());
                op_key(method, path)
            })
            .collect();
        self.operations
            .retain(|key, _| routes.contains(key.as_str()));
        self
    }

    /// Build a [`RouteCatalog`] from registered operations (test / drift helpers).
    pub fn documented_routes(&self) -> RouteCatalog {
        let mut catalog = RouteCatalog::new();
        for key in self.operations.keys() {
            let Some((method_raw, path)) = key.split_once(' ') else {
                continue;
            };
            let method = Method::from_bytes(method_raw.as_bytes()).unwrap_or(Method::GET);
            catalog = catalog.route(method, path);
        }
        catalog
    }

    /// Verified production path: route set and documentation set must match.
    pub fn build_checked(&self, catalog: &RouteCatalog) -> Result<Value, OpenApiError> {
        let mut route_keys = BTreeSet::new();
        for (raw_key, method) in catalog.routes() {
            let path = raw_key
                .split_once(' ')
                .map(|(_, p)| p)
                .unwrap_or(raw_key.as_str());
            let key = op_key(method, path);
            if !route_keys.insert(key.clone()) {
                return Err(OpenApiError::DuplicateRoute {
                    method: method_name(method).to_ascii_uppercase(),
                    path: openapi_path(path),
                });
            }
        }

        let mut ops = self.merged_operations(catalog);
        for key in &route_keys {
            if !ops.contains_key(key) {
                let (method, path) = split_op_key(key);
                return Err(OpenApiError::MissingOperation { method, path });
            }
        }
        for key in ops.keys() {
            if !route_keys.contains(key) {
                let (method, path) = split_op_key(key);
                return Err(OpenApiError::OrphanOperation { method, path });
            }
        }

        let known_schemas = self.known_schema_names();
        for (key, meta) in &ops {
            let (method, path) = split_op_key(key);
            if meta
                .operation_id
                .as_ref()
                .map(|s| s.trim().is_empty())
                .unwrap_or(true)
            {
                return Err(OpenApiError::MissingOperationId { method, path });
            }
            if meta.bearer_auth
                && meta
                    .permission
                    .as_ref()
                    .map(|s| s.trim().is_empty())
                    .unwrap_or(true)
            {
                return Err(OpenApiError::MissingPermission { method, path });
            }
            if let Some(schema) = &meta.request_schema {
                if !known_schemas.contains(schema.as_str()) {
                    return Err(OpenApiError::UnregisteredSchema {
                        method,
                        path,
                        schema: schema.clone(),
                    });
                }
            }
            for schema in meta.response_schemas.values() {
                if !known_schemas.contains(schema.as_str()) {
                    let (method, path) = split_op_key(key);
                    return Err(OpenApiError::UnregisteredSchema {
                        method,
                        path,
                        schema: schema.clone(),
                    });
                }
            }
        }

        let _ = &mut ops;
        Ok(self.build_with_ops(catalog, &ops))
    }

    fn merged_operations(&self, catalog: &RouteCatalog) -> BTreeMap<String, OperationDoc> {
        let mut ops = self.operations.clone();
        for (key, doc) in catalog.docs() {
            ops.entry(key.clone())
                .or_insert_with(|| OperationDoc::from_route_doc(doc));
        }
        ops
    }

    fn known_schema_names(&self) -> BTreeSet<&str> {
        let mut names: BTreeSet<&str> = self.schemas.keys().map(|s| s.as_str()).collect();
        if self.error_component {
            names.insert("ErrorEnvelope");
        }
        names
    }

    /// Build OpenAPI 3.0.3 JSON from catalog routes + optional metadata.
    ///
    /// Prefer [`Self::build_checked`] for production hosts.
    pub fn build(&self, catalog: &RouteCatalog) -> Value {
        let ops = self.merged_operations(catalog);
        self.build_with_ops(catalog, &ops)
    }

    fn build_with_ops(
        &self,
        catalog: &RouteCatalog,
        ops: &BTreeMap<String, OperationDoc>,
    ) -> Value {
        let mut paths: BTreeMap<String, Map<String, Value>> = BTreeMap::new();

        for (raw_key, method_ref) in catalog.routes() {
            let pattern = raw_key
                .split_once(' ')
                .map(|(_, p)| p)
                .unwrap_or(raw_key.as_str());
            let path = openapi_path(pattern);
            let method = method_name(method_ref);
            let key = op_key(method_ref, pattern);
            let meta = ops.get(&key).cloned().unwrap_or_default();

            let mut op = Map::new();
            if let Some(s) = meta.summary {
                op.insert("summary".into(), json!(s));
            } else {
                op.insert(
                    "summary".into(),
                    json!(format!("{} {}", method.to_uppercase(), path)),
                );
            }
            if let Some(d) = meta.description {
                op.insert("description".into(), json!(d));
            }
            if !meta.tags.is_empty() {
                op.insert("tags".into(), json!(meta.tags));
            }
            if let Some(id) = meta.operation_id {
                op.insert("operationId".into(), json!(id));
            }
            if meta.bearer_auth {
                op.insert("security".into(), json!([{ "bearerAuth": [] }]));
            }

            let mut params: Vec<Value> = path_param_names(pattern)
                .into_iter()
                .map(|name| {
                    json!({
                        "name": name,
                        "in": "path",
                        "required": true,
                        "schema": { "type": "string" }
                    })
                })
                .collect();
            params.extend(meta.parameters);
            if !params.is_empty() {
                op.insert("parameters".into(), json!(params));
            }
            if let Some(schema) = &meta.request_schema {
                op.insert(
                    "requestBody".into(),
                    json!({
                        "required": true,
                        "content": {
                            "application/json": {
                                "schema": { "$ref": format!("#/components/schemas/{schema}") }
                            }
                        }
                    }),
                );
            }

            let mut responses = Map::new();
            responses.insert("200".into(), json!({ "description": "OK" }));
            if self.error_component {
                for (status, desc) in [
                    ("400", "Bad request"),
                    ("401", "Unauthorized"),
                    ("403", "Forbidden"),
                    ("404", "Not found"),
                    ("429", "Too many requests"),
                    ("500", "Internal error"),
                ] {
                    responses.insert(
                        status.into(),
                        json!({
                            "description": desc,
                            "content": {
                                "application/json": {
                                    "schema": { "$ref": "#/components/schemas/ErrorEnvelope" }
                                }
                            }
                        }),
                    );
                }
            } else {
                responses.insert("default".into(), json!({ "description": "Error" }));
            }
            for (status, desc) in meta.responses {
                responses.insert(status, json!({ "description": desc }));
            }
            for (status, schema) in meta.response_schemas {
                responses.insert(
                    status,
                    json!({
                        "description": "OK",
                        "content": {
                            "application/json": {
                                "schema": { "$ref": format!("#/components/schemas/{schema}") }
                            }
                        }
                    }),
                );
            }
            op.insert("responses".into(), Value::Object(responses));

            paths
                .entry(path)
                .or_default()
                .insert(method, Value::Object(op));
        }

        let mut info = json!({
            "title": self.info.title,
            "version": self.info.version,
        });
        if let Some(desc) = &self.info.description {
            info.as_object_mut()
                .unwrap()
                .insert("description".into(), json!(desc));
        }

        let paths_obj: Map<String, Value> = paths
            .into_iter()
            .map(|(k, v)| (k, Value::Object(v)))
            .collect();

        let mut root = json!({
            "openapi": "3.0.3",
            "info": info,
            "paths": paths_obj,
        });

        let mut schemas = Map::new();
        if self.error_component {
            schemas.insert(
                "ErrorEnvelope".into(),
                json!({
                    "type": "object",
                    "required": ["error", "code", "message"],
                    "properties": {
                        "error": { "type": "string" },
                        "code": {
                            "type": "string",
                            "description": "Stable machine code (ADR-020); validation failures use validation_failed"
                        },
                        "message": { "type": "string" },
                        "details": {
                            "type": "object",
                            "description": "Present for validation_failed with a validation issue array",
                            "properties": {
                                "validation": {
                                    "type": "array",
                                    "items": {
                                        "type": "object",
                                        "required": ["field", "code", "message"],
                                        "properties": {
                                            "field": { "type": "string" },
                                            "code": { "type": "string" },
                                            "message": { "type": "string" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }),
            );
        }
        for (name, schema) in &self.schemas {
            schemas.insert(name.clone(), schema.clone());
        }

        if self.bearer_scheme || !schemas.is_empty() {
            let mut components = Map::new();
            if self.bearer_scheme {
                components.insert(
                    "securitySchemes".into(),
                    json!({
                        "bearerAuth": {
                            "type": "http",
                            "scheme": "bearer",
                            "bearerFormat": "session",
                            "description": "Session id from POST /auth/login"
                        }
                    }),
                );
            }
            if !schemas.is_empty() {
                components.insert("schemas".into(), Value::Object(schemas));
            }
            root.as_object_mut()
                .unwrap()
                .insert("components".into(), Value::Object(components));
        }

        root
    }
}

fn op_key(method: &Method, path: &str) -> String {
    format!(
        "{} {}",
        method_name(method).to_uppercase(),
        openapi_path(path)
    )
}

fn split_op_key(key: &str) -> (String, String) {
    match key.split_once(' ') {
        Some((method, path)) => (method.to_string(), path.to_string()),
        None => (key.to_string(), String::new()),
    }
}

fn method_name(method: &Method) -> String {
    method.as_str().to_ascii_lowercase()
}

/// `{id}` → `{id}` (OpenAPI path template already compatible).
fn openapi_path(pattern: &str) -> String {
    if pattern.starts_with('/') {
        pattern.to_string()
    } else {
        format!("/{pattern}")
    }
}

fn path_param_names(pattern: &str) -> Vec<String> {
    pattern
        .split('/')
        .filter_map(|seg| {
            seg.strip_prefix('{')
                .and_then(|s| s.strip_suffix('}'))
                .map(str::to_string)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_surface_docs_are_pruned_to_mounted_routes() {
        let catalog = RouteCatalog::new().route(Method::GET, "/mounted");
        let docs = OpenApiBuilder::new(OpenApiInfo::new("test", "1"))
            .operation(
                Method::GET,
                "/mounted",
                OperationDoc::new().operation_id("mounted"),
            )
            .operation(
                Method::GET,
                "/optional",
                OperationDoc::new().operation_id("optional"),
            )
            .retain_catalog_routes(&catalog);
        docs.build_checked(&catalog)
            .expect("mounted route remains documented");
    }
}
