//! `forge check` — host/profile validation reused from production validators.
//!
//! Covers the same classes of failure that stop host startup:
//! - OpenAPI route uniqueness (`build_checked`)
//! - Migration applied-checksum integrity (`Migrator::check`)
//! - Profile resolve + seam preflight (`forge-compose`)
//! - Process role parsing (`ProcessRole::from_str`)

use crate::commands::doctor::{classify_failure, DoctorReport};
use crate::commands::migrate;
use crate::error::{CliError, CliResult};
use forge_compose::{
    apply_patches, dump_profile, preflight_seams, ModuleRow, ProfileManifest, ResolvedProfile,
};
use forge_kernel::module::ModuleDescriptor;
use forge_kernel::runtime::ProcessRole;
use forge_web_axum::{OpenApiBuilder, OpenApiError, OpenApiInfo, OperationDoc, RouteCatalog};
use http::Method;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    pub ok: bool,
    pub errors: Vec<String>,
}

impl CheckReport {
    /// Map each error string into a frozen [`DoctorReport`] (Plan 3B Task 5).
    pub fn doctor_reports(&self, path: &str) -> Vec<DoctorReport> {
        self.errors
            .iter()
            .map(|e| classify_failure(e, path))
            .collect()
    }
}

/// Validate route uniqueness using the same OpenAPI checked builder as host startup.
pub fn check_routes(paths: &[(&str, Method)]) -> CheckReport {
    let mut catalog = RouteCatalog::new();
    let mut builder = OpenApiBuilder::new(OpenApiInfo::new("forge-check", "0.1.0"));
    let mut seen = std::collections::BTreeSet::new();
    for (i, (path, method)) in paths.iter().enumerate() {
        match method {
            &Method::GET | &Method::POST | &Method::PUT | &Method::PATCH | &Method::DELETE => {}
            other => {
                return CheckReport {
                    ok: false,
                    errors: vec![format!("unsupported method for check: {other:?}")],
                };
            }
        }
        let key = format!("{method} {path}");
        if !seen.insert(key) {
            return CheckReport {
                ok: false,
                errors: vec![format!("duplicate route {method} {path}")],
            };
        }
        catalog = catalog.route(method.clone(), *path);
        builder = builder.operation(
            method.clone(),
            *path,
            OperationDoc::new()
                .operation_id(format!("op{i}"))
                .summary(format!("check {path}")),
        );
    }
    match builder.build_checked(&catalog) {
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

/// Resolve + seam preflight for a synthetic profile (same compose path as hosts).
pub fn check_profile_compose(rows: &[ModuleRow]) -> CheckReport {
    let profile = ProfileManifest {
        name: "check".into(),
        kind: forge_compose::HostKind::Admin,
        bundles: Vec::new(),
        modules: rows.to_vec(),
        ai: None,
        assistant: None,
        compile: None,
    };
    let resolved = ResolvedProfile {
        name: profile.name.clone(),
        kind: profile.kind,
        modules: apply_patches(&[], &profile.modules),
        ai: None,
        assistant: None,
        compile_features: Vec::new(),
        compile_declared: false,
    };
    let _ = dump_profile(&resolved);
    match preflight_seams(&resolved, |module_id| {
        // ModuleId is &'static; map known check fixtures explicitly.
        match module_id {
            "forge.module.system" => Some(ModuleDescriptor::new("forge.module.system")),
            "forge.module.task" => Some(ModuleDescriptor::new("forge.module.task")),
            "forge.module.storage" => Some(ModuleDescriptor::new("forge.module.storage")),
            _ => None,
        }
    }) {
        Ok(()) => CheckReport {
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

fn sample_profile_rows() -> Vec<ModuleRow> {
    vec![
        ModuleRow {
            id: "system".into(),
            module: "forge.module.system".into(),
            enable: true,
            config: toml::Value::Table(Default::default()),
        },
        ModuleRow {
            id: "task".into(),
            module: "forge.module.task".into(),
            enable: true,
            config: toml::Value::Table(Default::default()),
        },
    ]
}

pub async fn run_default() -> CliResult<()> {
    let mut errors = Vec::new();

    let routes = check_routes(&[("/health", Method::GET), ("/ready", Method::GET)]);
    if !routes.ok {
        errors.extend(routes.errors);
    }

    let profile = check_profile_compose(&sample_profile_rows());
    if !profile.ok {
        errors.extend(profile.errors);
    }

    let role = check_process_role("all");
    if !role.ok {
        errors.extend(role.errors);
    }

    // Sample-migration smoke only: exercises Migrator::check mechanics with
    // fixture SQL. Product release evidence is `forge-data` migration_checksum
    // tests + the host ledger apply path — not this CLI demo.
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
        println!("check: ok (routes + profile + process-role + sample-migrate)");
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

pub fn run_profile(rows: &[ModuleRow]) -> CliResult<()> {
    let report = check_profile_compose(rows);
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
