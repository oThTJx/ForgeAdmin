//! Stable route documentation contract used by OpenAPI generation.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Declared HTTP operation metadata for a single route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteDoc {
    /// Uppercase HTTP method (`GET`, `POST`, …).
    pub method: String,
    /// Normalized absolute path (`/admin/users/{id}`).
    pub path: String,
    /// Stable OpenAPI `operationId`.
    pub operation_id: String,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub tags: Vec<String>,
    /// Required permission code when the route is authorization-gated.
    pub permission: Option<String>,
    /// Whether Bearer/session auth is required.
    pub bearer_auth: bool,
    /// Whether clients may safely retry with an idempotency key.
    pub idempotent: bool,
    /// Request body schema name (components.schemas).
    pub request_schema: Option<String>,
    /// Response status → schema name.
    pub response_schemas: BTreeMap<String, String>,
    /// Named middleware requirements (informational / checks).
    pub middleware: Vec<String>,
}

impl RouteDoc {
    pub fn key(&self) -> String {
        format!(
            "{} {}",
            self.method.to_ascii_uppercase(),
            normalize_path(&self.path)
        )
    }
}

/// Fluent builder for [`RouteDoc`].
#[derive(Debug, Clone)]
pub struct RouteDocBuilder {
    method: String,
    path: String,
    operation_id: Option<String>,
    summary: Option<String>,
    description: Option<String>,
    tags: Vec<String>,
    permission: Option<String>,
    bearer_auth: bool,
    idempotent: bool,
    request_schema: Option<String>,
    response_schemas: BTreeMap<String, String>,
    middleware: Vec<String>,
}

impl RouteDocBuilder {
    pub fn new(method: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            method: method.into().to_ascii_uppercase(),
            path: normalize_path(&path.into()),
            operation_id: None,
            summary: None,
            description: None,
            tags: Vec::new(),
            permission: None,
            bearer_auth: false,
            idempotent: false,
            request_schema: None,
            response_schemas: BTreeMap::new(),
            middleware: Vec::new(),
        }
    }

    pub fn operation_id(mut self, id: impl Into<String>) -> Self {
        self.operation_id = Some(id.into());
        self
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

    pub fn permission(mut self, code: impl Into<String>) -> Self {
        self.permission = Some(code.into());
        self
    }

    pub fn bearer_auth(mut self) -> Self {
        self.bearer_auth = true;
        self
    }

    pub fn idempotent(mut self) -> Self {
        self.idempotent = true;
        self
    }

    pub fn request_schema(mut self, name: impl Into<String>) -> Self {
        self.request_schema = Some(name.into());
        self
    }

    pub fn response_schema(mut self, status: impl Into<String>, schema: impl Into<String>) -> Self {
        self.response_schemas.insert(status.into(), schema.into());
        self
    }

    pub fn middleware(mut self, name: impl Into<String>) -> Self {
        self.middleware.push(name.into());
        self
    }

    pub fn build(self) -> Result<RouteDoc, RouteDocError> {
        let operation_id = self
            .operation_id
            .filter(|s| !s.trim().is_empty())
            .ok_or(RouteDocError::MissingOperationId)?;
        if self.bearer_auth && self.permission.is_none() {
            return Err(RouteDocError::MissingPermission {
                method: self.method.clone(),
                path: self.path.clone(),
            });
        }
        Ok(RouteDoc {
            method: self.method,
            path: self.path,
            operation_id,
            summary: self.summary,
            description: self.description,
            tags: self.tags,
            permission: self.permission,
            bearer_auth: self.bearer_auth,
            idempotent: self.idempotent,
            request_schema: self.request_schema,
            response_schemas: self.response_schemas,
            middleware: self.middleware,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RouteDocError {
    #[error("route documentation requires a non-empty operation_id")]
    MissingOperationId,
    #[error("bearer-auth route {method} {path} requires a permission declaration")]
    MissingPermission { method: String, path: String },
}

fn normalize_path(path: &str) -> String {
    if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    }
}
