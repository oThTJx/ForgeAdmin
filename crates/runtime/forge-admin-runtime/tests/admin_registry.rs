use forge_admin_runtime::{
    notes_resource, AdminResourceSpec, AdminRuntime, MemoryJsonStore, PermissionPolicy,
};
use forge_contracts::admin::FieldSpec;
use std::sync::Arc;

#[test]
fn duplicate_resource_id_is_rejected() {
    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    let store = Arc::new(MemoryJsonStore::new());
    rt.register(notes_resource(), store.clone())
        .expect("first register");
    let err = rt.register(notes_resource(), store).expect_err("duplicate");
    assert!(err.to_string().contains("duplicate"));
}

#[test]
fn missing_access_permission_is_rejected() {
    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    let store = Arc::new(MemoryJsonStore::new());
    let mut spec = AdminResourceSpec::new("x", "x.access").field(FieldSpec::text("id"));
    spec.permissions.access.clear();
    let err = rt.register(spec, store).expect_err("no access");
    assert!(err.to_string().contains("access permission"));
}

#[test]
fn provider_requires_registered_spec() {
    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    let store = Arc::new(MemoryJsonStore::new());
    rt.register(notes_resource(), store).unwrap();
    assert!(rt.spec("notes").is_ok());
    assert!(rt.spec("missing").is_err());
    assert_eq!(rt.spec("notes").unwrap().id, "notes");
}

#[test]
fn register_accepts_only_admin_resource_spec() {
    // Compile-time shape: notes_resource() is AdminResourceSpec.
    let spec: AdminResourceSpec = notes_resource();
    assert!(!spec.permissions.access.is_empty());
}
