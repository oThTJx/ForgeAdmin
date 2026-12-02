//! `forge check` — host/extension validation reused from production validators.

use crate::error::{CliError, CliResult};
use forge_web::{
    HandlerFn, Json, Method, OpenApiBuilder, OpenApiError, OpenApiInfo, OperationDoc, Router,
};
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    pub ok: bool,
    pub errors: Vec<String>,
}

async fn ok_handler() -> Json<serde_json::Value> {
    Json(json!({}))
}

/// Validate route uniqueness using the same OpenAPI checked builder as host startup.
pub fn check_routes(paths: &[(&str, Method)]) -> CheckReport {
    let mut router = Router::new();
    let mut builder = OpenApiBuilder::new(OpenApiInfo::new("forge-check", "0.1.0"));
    for (i, (path, method)) in paths.iter().enumerate() {
        let handler = HandlerFn::new(ok_handler);
        router = match method {
            &Method::GET => router.get(*path, handler),
            &Method::POST => router.post(*path, handler),
            &Method::PUT => router.put(*path, handler),
            &Method::PATCH => router.patch(*path, handler),
            &Method::DELETE => router.delete(*path, handler),
            other => {
                return CheckReport {
                    ok: false,
                    errors: vec![format!("unsupported method for check: {other:?}")],
                };
            }
        };
        builder = builder.operation(
            method.clone(),
            *path,
            OperationDoc::new()
                .operation_id(format!("op{i}"))
                .summary(format!("check {path}")),
        );
    }
    match builder.build_checked(&router) {
        Ok(_) => CheckReport {
            ok: true,
            errors: Vec::new(),
        },
        Err(OpenApiError::DuplicateRoute { method, path }) => CheckReport {
            ok: false,
            errors: vec![format!("duplicate route {method} {path}")],
        },
        Err(e) => CheckReport {
            ok: false,
            errors: vec![e.to_string()],
        },
    }
}

pub fn run_default() -> CliResult<()> {
    let report = check_routes(&[("/health", Method::GET), ("/ready", Method::GET)]);
    if report.ok {
        println!("check: ok");
        Ok(())
    } else {
        Err(CliError::Validation(report.errors.join("; ")))
    }
}

/// Library helper used by tests and future host-manifest check.
pub fn run_routes(paths: &[(&str, Method)]) -> CliResult<()> {
    let report = check_routes(paths);
    if report.ok {
        Ok(())
    } else {
        Err(CliError::Validation(report.errors.join("; ")))
    }
}
