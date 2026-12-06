//! Phase 0 Task 3 — tenant required mode preflight + allowlist.

use forge_admin_runtime::{AdminFieldSpec, AdminResourceSpec};
use forge_admin_server::config::{
    default_tenant_unscoped_allow, parse_tenant_unscoped_allow, tenant_resource_unscoped_allowed,
};
use forge_admin_server::wiring::admin::preflight_tenant_fields;

fn business(id: &str, tenant: bool) -> AdminResourceSpec {
    let mut s = AdminResourceSpec::new(id, "access");
    s.owner_id = "forge.module.crm".into();
    if tenant {
        s = s.field(AdminFieldSpec::text("tenant_id"));
    }
    s.field(AdminFieldSpec::text("title"))
}

#[test]
fn crm_without_tenant_fails_closed() {
    let allow = default_tenant_unscoped_allow();
    let err = preflight_tenant_fields(&[business("customers", false)], "tenant_id", &allow)
        .expect_err("customers must fail without allowlist");
    assert!(err.contains("customers"));
}

#[test]
fn crm_on_allowlist_boots() {
    let allow = parse_tenant_unscoped_allow(Some("customers,opportunities"));
    assert!(tenant_resource_unscoped_allowed("customers", &allow));
    preflight_tenant_fields(&[business("customers", false)], "tenant_id", &allow)
        .expect("allowlisted CRM resource ok");
}

#[test]
fn orders_with_tenant_field_ok() {
    let allow = default_tenant_unscoped_allow();
    preflight_tenant_fields(&[business("orders", true)], "tenant_id", &allow).unwrap();
}
