//! Minimal OpenAPI 3 document builder from Router (ADR-016).
//!
//! Generates path skeletons from registered routes; optional operation metadata
//! can be attached. No schema codegen in this slice.

use crate::request::Method;
use crate::router::Router;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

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
    /// Extra OpenAPI parameter objects (typically `in: query`).
    pub parameters: Vec<Value>,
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

    /// Refine-style list query: `_start`/`_end`/`_sort`/`_order` (+ field filters as free-form).
    pub fn refine_list_query(self) -> Self {
        self.query_param("_start", "Offset (Refine simple-rest)")
            .query_param("_end", "Exclusive end index (_end - _start = limit)")
            .query_param("_sort", "Sort field")
            .query_param("_order", "asc | desc")
            .query_param("limit", "Page size (alias)")
            .query_param("offset", "Offset (alias)")
    }
}

#[derive(Debug, Clone)]
pub struct OpenApiBuilder {
    info: OpenApiInfo,
    /// key: "METHOD path" e.g. "GET /health"
    operations: BTreeMap<String, OperationDoc>,
}

impl OpenApiBuilder {
    pub fn new(info: OpenApiInfo) -> Self {
        Self {
            info,
            operations: BTreeMap::new(),
        }
    }

    pub fn operation(mut self, method: Method, path: impl Into<String>, doc: OperationDoc) -> Self {
        let key = op_key(&method, &path.into());
        self.operations.insert(key, doc);
        self
    }

    /// Build OpenAPI 3.0.3 JSON from router routes + optional metadata.
    pub fn build(&self, router: &Router) -> Value {
        let mut paths: BTreeMap<String, Map<String, Value>> = BTreeMap::new();

        for route in router.routes() {
            let pattern = route.pattern.as_ref();
            let path = openapi_path(pattern);
            let method = method_name(&route.method);
            let key = op_key(&route.method, pattern);
            let meta = self.operations.get(&key).cloned().unwrap_or_default();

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
            // Path params from `{name}` segments + optional query params from metadata.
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
            op.insert(
                "responses".into(),
                json!({
                    "200": { "description": "OK" },
                    "default": { "description": "Error" }
                }),
            );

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

        json!({
            "openapi": "3.0.3",
            "info": info,
            "paths": paths_obj,
        })
    }
}

fn op_key(method: &Method, path: &str) -> String {
    format!("{} {}", method_name(method).to_uppercase(), path)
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
