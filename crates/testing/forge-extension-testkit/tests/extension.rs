use forge_contracts::admin::{AdminResourceSpec, FieldSpec, RelationSpec};
use forge_extension_api::{ContributionDescriptor, ContributionKind, ExtensionManifest};
use forge_extension_testkit::assertions::{assert_err_contains, assert_harness_code, assert_ok};
use forge_extension_testkit::{
    incompatible_api_range, package_extension, sample_manifest, ExtensionHarness,
};
use std::fs;
use tempfile::tempdir;

#[test]
fn valid_extension_passes_conformance() {
    let harness =
        ExtensionHarness::new(sample_manifest("forge.extension.sample")).with_resources(vec![
            AdminResourceSpec::new("notes", "notes.access")
                .field(FieldSpec::text("id"))
                .field(FieldSpec::text("title")),
        ]);
    assert_ok(harness.manifest_valid(), "manifest");
    assert_ok(harness.contributions_valid(), "contributions");
    assert_ok(harness.conformance(), "conformance");
}

#[test]
fn missing_capability_fails() {
    let mut manifest = ExtensionManifest::compiled("forge.extension.sample", "0.1.0");
    manifest.capabilities = vec!["route".into()];
    manifest.contributions = vec![ContributionDescriptor::owned(
        "forge.extension.sample",
        ContributionKind::Menu,
        "sample.menu",
    )];
    let harness = ExtensionHarness::new(manifest);
    assert_harness_code(harness.contributions_valid(), "missing_capability");
}

#[test]
fn duplicate_resource_fails() {
    let mut manifest = sample_manifest("forge.extension.sample");
    manifest.capabilities.push("resource".into());
    manifest.contributions.push(ContributionDescriptor::owned(
        "forge.extension.sample",
        ContributionKind::Resource,
        "orders",
    ));
    manifest.contributions.push(ContributionDescriptor::owned(
        "forge.extension.sample",
        ContributionKind::Resource,
        "orders",
    ));
    let harness = ExtensionHarness::new(manifest);
    // Preflight catches duplicate contributions first.
    assert_err_contains(
        harness.contributions_valid(),
        "orders",
        "duplicate resource",
    );
}

#[test]
fn broken_relation_fails() {
    let orders = AdminResourceSpec::new("orders", "orders.access")
        .field(FieldSpec::text("id"))
        .field(FieldSpec::text("customer_id"))
        .relation(RelationSpec::belongs_to("customer_id", "customers", "id"));
    let harness = ExtensionHarness::new(sample_manifest("forge.extension.sample"))
        .with_resources(vec![orders]);
    assert_harness_code(harness.conformance(), "broken_relation");
}

#[test]
fn missing_openapi_route_fails() {
    let mut manifest = sample_manifest("forge.extension.sample");
    manifest.capabilities.push("openapi".into());
    manifest.contributions.push(ContributionDescriptor::owned(
        "forge.extension.sample",
        ContributionKind::OpenApi,
        "listOrders",
    ));
    let harness = ExtensionHarness::new(manifest).with_openapi_routes(["health"]);
    assert_harness_code(harness.conformance(), "missing_openapi_route");
}

#[test]
fn incompatible_api_range_fails() {
    let mut manifest = sample_manifest("forge.extension.sample");
    manifest.api_version = incompatible_api_range();
    let harness = ExtensionHarness::new(manifest);
    assert_harness_code(harness.manifest_valid(), "incompatible_api");
}

#[test]
fn mismatched_package_checksum_fails() {
    let harness = ExtensionHarness::new(sample_manifest("forge.extension.sample"))
        .with_package_checksum("deadbeef");
    assert_harness_code(harness.conformance(), "checksum_mismatch");
}

#[test]
fn package_rejects_checksum_mismatch_on_disk() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let manifest = sample_manifest("forge.extension.pack");
    fs::write(
        root.join("extension.manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(root.join("LICENSE"), "MIT\n").unwrap();
    fs::write(root.join("CHECKSUM"), "not-the-real-checksum\n").unwrap();
    assert_harness_code(package_extension(root).map(|_| ()), "checksum_mismatch");
}

#[test]
fn remote_extension_compiles_outside_workspace() {
    let dir = tempdir().unwrap();
    let dest = dir.path().join("remote-extension");
    forge_cli::commands::extension::new_extension(&dest).expect("scaffold");
    forge_cli::commands::extension::test_extension(&dest).expect("compile + preflight");
}
