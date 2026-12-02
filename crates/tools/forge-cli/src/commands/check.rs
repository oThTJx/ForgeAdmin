//! `forge check` — host/extension validation reused from production validators.
//!
//! Covers the same classes of failure that stop host startup:
//! - OpenAPI route uniqueness (`build_checked`)
//! - Migration applied-checksum integrity (`Migrator::check`)
//! - Extension catalog preflight (duplicate ids / contributions)
//! - Process role parsing (`ProcessRole::from_str`)

use crate::commands::migrate;
use crate::error::{CliError, CliResult};
use forge_contracts::PlatformVersion;
use forge_extension_api::contribution::ContributionDescriptor;
use forge_extension_api::manifest::ExtensionManifest;
use forge_extension_api::preflight::ExtensionPreflight;
use forge_kernel::runtime::ProcessRole;
use forge_web::{
    HandlerFn, Json, Method, OpenApiBuilder, OpenApiError, OpenApiInfo, OperationDoc, Router,
};
use serde_json::json;
use std::str::FromStr;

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

/// Same extension catalog preflight used by `ExtensionHost` before side effects.
pub fn check_extension_preflight(manifests: &[ExtensionManifest]) -> CheckReport {
    let mut preflight = ExtensionPreflight::new(PlatformVersion::new(1, 0, 0));
    for manifest in manifests {
        if let Err(e) = preflight.register(manifest.clone()) {
            return CheckReport {
                ok: false,
                errors: vec![e.to_string()],
            };
        }
    }
    match preflight.validate() {
        Ok(_) => CheckReport {
            ok: true,
            errors: Vec::new(),
        },
        Err(e) => CheckReport {
            ok: false,
            errors: vec![e.to_string()],
        },
    }
}

/// Same `ProcessRole` parse path as host config (`FORGE_PROCESS_ROLE`).
pub fn check_process_role(raw: &str) -> CheckReport {
    match ProcessRole::from_str(raw) {
        Ok(_) => CheckReport {
            ok: true,
            errors: Vec::new(),
        },
        Err(e) => CheckReport {
            ok: false,
            errors: vec![e.to_string()],
        },
    }
}

fn sample_extension_catalog() -> Vec<ExtensionManifest> {
    let mut a = ExtensionManifest::compiled("forge.extension.check.a", "0.1.0");
    a.contributions = vec![ContributionDescriptor::route("GET", "/check/a")];
    let mut b = ExtensionManifest::compiled("forge.extension.check.b", "0.1.0");
    b.contributions = vec![ContributionDescriptor::route("GET", "/check/b")];
    vec![a, b]
}

pub async fn run_default() -> CliResult<()> {
    let mut errors = Vec::new();

    let routes = check_routes(&[("/health", Method::GET), ("/ready", Method::GET)]);
    if !routes.ok {
        errors.extend(routes.errors);
    }

    let extensions = check_extension_preflight(&sample_extension_catalog());
    if !extensions.ok {
        errors.extend(extensions.errors);
    }

    let role = check_process_role("all");
    if !role.ok {
        errors.extend(role.errors);
    }

    // Same Migrator::check path as `forge migrate check` / host migrate gate.
    {
        use forge_data::MemoryMigrationStore;
        let store = MemoryMigrationStore::new();
        match migrate::sample_migrations() {
            Ok(migrator) => {
                if let Err(e) = migrator.up(&store).await {
                    errors.push(e.to_string());
                } else if let Err(e) = migrate::check(&migrator, &store).await {
                    errors.push(e.to_string());
                }
            }
            Err(e) => errors.push(e.to_string()),
        }
    }

    if errors.is_empty() {
        println!("check: ok (routes + extensions + process-role + migrate)");
        Ok(())
    } else {
        Err(CliError::Validation(errors.join("; ")))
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

pub fn run_extensions(manifests: &[ExtensionManifest]) -> CliResult<()> {
    let report = check_extension_preflight(manifests);
    if report.ok {
        Ok(())
    } else {
        Err(CliError::Validation(report.errors.join("; ")))
    }
}

pub fn run_process_role(raw: &str) -> CliResult<()> {
    let report = check_process_role(raw);
    if report.ok {
        Ok(())
    } else {
        Err(CliError::Validation(report.errors.join("; ")))
    }
}
