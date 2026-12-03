use forge_cli::commands::{check, doctor, extension, migrate, schema};
use forge_cli::{CliError, INCOMPATIBLE_STATE, VALIDATION};
use forge_web::Method;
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
fn check_exits_validation_for_extension_preflight_conflict() {
    use forge_extension_api::contribution::ContributionDescriptor;
    use forge_extension_api::manifest::ExtensionManifest;

    let mut first = ExtensionManifest::compiled("forge.extension.a", "0.1.0");
    first.contributions = vec![ContributionDescriptor::route("GET", "/users/{id}")];
    let mut second = ExtensionManifest::compiled("forge.extension.b", "0.1.0");
    second.contributions = vec![ContributionDescriptor::route("GET", "/users/{uid}")];
    let err = check::run_extensions(&[first, second]).expect_err("conflict must fail");
    assert_eq!(err.exit_code(), VALIDATION);
    assert!(err.to_string().contains("duplicate"), "{err}");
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

#[test]
fn extension_new_generates_external_extension_that_compiles() {
    let dir = tempdir().expect("temp");
    let dest = dir.path().join("sample-ext");
    extension::new_extension(&dest).expect("scaffold");
    assert!(dest.join("Cargo.toml").is_file());
    assert!(dest.join("src/lib.rs").is_file());
    assert!(dest.join("extension.manifest.json").is_file());
    extension::test_extension(&dest).expect("extension test / cargo check");
}
