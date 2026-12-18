use forge_cli::commands::{check, doctor, inspect, migrate, schema};
use forge_cli::{CliError, INCOMPATIBLE_STATE, VALIDATION};
use forge_compose::ModuleRow;
use http::Method;
use std::fs;
use tempfile::tempdir;

#[test]
fn check_exits_validation_for_duplicate_routes() {
    let err = check::run_routes(&[("/items", Method::GET), ("/items", Method::GET)])
        .expect_err("duplicates must fail");
    assert_eq!(err.exit_code(), VALIDATION);
    assert!(
        matches!(err, CliError::Validation(ref msg) if msg.contains("duplicate")),
        "{err}"
    );
}

#[test]
fn check_exits_validation_for_unknown_module_in_profile() {
    let rows = vec![ModuleRow {
        id: "ghost".into(),
        module: "forge.module.missing".into(),
        enable: true,
        config: toml::Value::Table(Default::default()),
    }];
    let err = check::run_profile(&rows).expect_err("unknown module must fail");
    assert_eq!(err.exit_code(), VALIDATION);
    assert!(
        err.to_string().contains("unknown") || err.to_string().contains("missing"),
        "{err}"
    );
}

#[test]
fn check_exits_validation_for_bad_process_role() {
    let err = check::run_process_role("not-a-role").expect_err("bad role");
    assert_eq!(err.exit_code(), VALIDATION);
    assert!(err.to_string().contains("process role"), "{err}");
}

#[tokio::test]
async fn check_default_passes_startup_aligned_gates() {
    check::run_default().await.expect("check ok");
}

#[test]
fn doctor_prints_actionable_diagnostics() {
    let cwd = std::env::current_dir().expect("cwd");
    let diags = doctor::collect_diagnostics(cwd);
    assert!(diags.iter().any(|d| d.code == "cargo"));
    assert!(diags.iter().any(|d| d.code == "workspace"));
    assert!(diags.iter().any(|d| d.code == "database_url"));
    for d in &diags {
        assert!(!d.hint.is_empty(), "diagnostic {} needs a hint", d.code);
    }
}

#[test]
fn inspect_json_is_versioned_and_deterministic() {
    let a = inspect::empty_catalog_json(&["forge.module.system", "forge.module.task"])
        .expect("inspect a");
    let b = inspect::empty_catalog_json(&["forge.module.system", "forge.module.task"])
        .expect("inspect b");
    assert_eq!(a, b);
    let value: serde_json::Value = serde_json::from_str(&a).expect("json");
    assert_eq!(value["inspect_schema_version"], 1);
    for key in [
        "profile",
        "modules",
        "seams",
        "capabilities",
        "projections",
        "diagnostics",
    ] {
        assert!(value.get(key).is_some(), "missing {key}");
    }
    let modules = value["modules"].as_array().unwrap();
    assert_eq!(modules.len(), 2);
    assert_eq!(modules[0]["id"], "forge.module.system");
    assert_eq!(modules[1]["id"], "forge.module.task");
    assert!(value["capabilities"].as_array().unwrap().is_empty());
    let doc = inspect::parse_inspect_json(&a).expect("parse");
    assert_eq!(doc.inspect_schema_version, inspect::INSPECT_SCHEMA_VERSION);
}

#[test]
fn workspace_inspect_emits_capability_ids() {
    let a = inspect::workspace_catalog_json().expect("workspace inspect a");
    let b = inspect::workspace_catalog_json().expect("workspace inspect b");
    assert_eq!(a, b, "workspace inspect must be deterministic");
    let value: serde_json::Value = serde_json::from_str(&a).expect("json");
    assert_eq!(value["inspect_schema_version"], 1);
    let caps = value["capabilities"]
        .as_array()
        .expect("capabilities array");
    assert!(
        !caps.is_empty(),
        "expected Contribution-backed capabilities"
    );
    let ids: Vec<&str> = caps
        .iter()
        .filter_map(|c| c["descriptor"]["id"].as_str())
        .collect();
    // `distribution` deliberately has no parallel Capability accrual surface
    // (its jobs own accrual), so it is asserted as a module, not a capability.
    let modules: Vec<&str> = value["modules"]
        .as_array()
        .expect("modules array")
        .iter()
        .filter_map(|module| module["id"].as_str())
        .collect();
    assert!(
        modules.contains(&"forge.module.distribution"),
        "missing forge.module.distribution in {modules:?}"
    );
    assert!(
        ids.contains(&"analytics.query"),
        "missing analytics.query in {ids:?}"
    );
    // Sorted by catalog inspect order — assert lexicographic on ids.
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted, "capability ids must be sorted");
}

#[test]
fn inspect_rejects_unsupported_major() {
    let err = inspect::require_inspect_major(99).expect_err("major");
    assert_eq!(err.exit_code(), INCOMPATIBLE_STATE);
    assert!(
        err.to_string()
            .contains(inspect::INSPECT_SCHEMA_VERSION_UNSUPPORTED),
        "{err}"
    );
}

#[test]
fn inspect_missing_capability_emits_diagnostic() {
    use forge_compose::build_capability_catalog;
    use forge_kernel::core::ModuleId;

    let ids = [ModuleId::new("forge.module.demo")];
    let catalog = build_capability_catalog(&ids, Vec::new()).expect("catalog");
    let doc = inspect::build_inspect_document(
        "demo",
        "minimal",
        &[("forge.module.demo".into(), true)],
        &[("http.health".into(), "forge.module.demo".into())],
        &catalog,
        vec![inspect::InspectDiagnostic {
            code: "CAPABILITY_MISSING".into(),
            message: "required capability `demo.query` not observed".into(),
        }],
    )
    .expect("doc");
    let raw = inspect::render_document(&doc).expect("json");
    let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["diagnostics"][0]["code"], "CAPABILITY_MISSING");
    assert_eq!(value["seams"][0]["name"], "http.health");
}

#[test]
fn schema_export_writes_deterministic_json() {
    let dir = tempdir().expect("temp");
    let a = dir.path().join("a.json");
    let b = dir.path().join("b.json");
    let resources = schema::sample_resources();
    schema::export_to(&a, &resources).expect("export a");
    schema::export_to(&b, &resources).expect("export b");
    let left = fs::read_to_string(&a).unwrap();
    let right = fs::read_to_string(&b).unwrap();
    assert_eq!(left, right);
    let value: serde_json::Value = serde_json::from_str(&left).unwrap();
    assert!(value.get("checksum").and_then(|v| v.as_str()).is_some());
    assert!(value
        .get("schema_version")
        .and_then(|v| v.as_u64())
        .is_some());
    assert!(value.get("resources").and_then(|v| v.as_array()).is_some());
}

#[tokio::test]
async fn migrate_check_rejects_changed_applied_checksum() {
    let err = migrate::check_changed_applied_sql()
        .await
        .expect_err("checksum must fail");
    assert_eq!(err.exit_code(), INCOMPATIBLE_STATE);
    assert!(
        matches!(err, CliError::IncompatibleState(ref msg) if msg.contains("checksum")),
        "{err}"
    );
}
