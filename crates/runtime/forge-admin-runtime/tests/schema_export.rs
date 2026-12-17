use forge_admin_runtime::{
    build_admin_schema, build_admin_schema_for_sku, export_admin_schema, AdminFieldSpec,
    AdminResourceSpec,
};
use forge_contracts::admin::LocalizedText;

fn base_specs() -> Vec<AdminResourceSpec> {
    let orders = AdminResourceSpec::new("orders", "orders.access")
        .named_action("create", "orders.create")
        .text_fields(["id", "title"]);
    let notes = AdminResourceSpec::new("notes", "notes.access")
        .named_action("create", "notes.create")
        .text_fields(["id", "title"])
        .field({
            let mut f = AdminFieldSpec::text("body");
            f.labels = Some(LocalizedText::new("Body"));
            f
        });
    // Unsorted input order on purpose.
    vec![orders, notes]
}

#[test]
fn export_is_sorted_and_checksum_stable() {
    let a = build_admin_schema(&base_specs());
    let b = build_admin_schema(&base_specs());
    assert_eq!(a.checksum, b.checksum);
    assert_eq!(a.resources[0].id, "notes");
    assert_eq!(a.resources[1].id, "orders");
    let note_fields: Vec<_> = a.resources[0]
        .fields
        .iter()
        .map(|f| f.key.as_str())
        .collect();
    assert!(note_fields.windows(2).all(|w| w[0] <= w[1]));
}

#[test]
fn sku_metadata_is_carried_without_changing_contract_checksum() {
    let base = build_admin_schema(&base_specs());
    let modules = vec!["forge.module.system".to_string()];
    let features = vec!["module-console".to_string()];
    let sku = build_admin_schema_for_sku(&base_specs(), &[], &modules, &features);
    assert_eq!(base.checksum, sku.checksum);
    assert_eq!(sku.compiled_modules, modules);
    assert_eq!(sku.compiled_features, features);
}

#[test]
fn checksum_changes_when_field_label_changes() {
    let mut specs = base_specs();
    let before = build_admin_schema(&specs).checksum;
    if let Some(body) = specs[1].fields.iter_mut().find(|f| f.key == "body") {
        body.labels = Some(LocalizedText::new("Note body"));
    }
    let after = build_admin_schema(&specs).checksum;
    assert_ne!(before, after);
}

#[test]
fn export_admin_schema_writes_json_file() {
    let dir =
        std::env::temp_dir().join(format!("forge-admin-schema-export-{}", std::process::id()));
    let path = dir.join("admin-schema.json");
    export_admin_schema(&path, &base_specs()).expect("write");
    let text = std::fs::read_to_string(&path).expect("read");
    let value: serde_json::Value = serde_json::from_str(&text).expect("json");
    assert!(value.get("checksum").and_then(|v| v.as_str()).is_some());
    assert_eq!(
        value
            .get("compiled_modules")
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(0)
    );
    assert_eq!(
        value
            .get("resources")
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(2)
    );
    let _ = std::fs::remove_dir_all(dir);
}
