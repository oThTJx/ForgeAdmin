//! Deployment-console gate: the platform domain is a session property, not a
//! permission code. Tenant-domain actors stay out even with the code; the super
//! admin flag never bypasses the domain gate on its own.

use forge_auth::{CurrentUser, UserAccount, UserStatus};
use forge_kernel::core::{AttrMap, Identity};
use forge_module_system::tenant::{require_platform_domain, tenant_filter};
use forge_web_axum::WebError;
use std::collections::BTreeMap;

fn actor(tenant: forge_auth::TenantBinding, super_admin: bool) -> CurrentUser {
    CurrentUser {
        session_id: "s1".into(),
        user: UserAccount {
            id: "u1".into(),
            username: "u1".into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: vec!["system.tenant.access".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
            is_super_admin: super_admin,
        },
        identity: Identity::default(),
        tenant,
        product_id: None,
        effective_permissions: None,
    }
}

#[test]
fn tenant_domain_is_rejected_even_with_permission_code() {
    let err = require_platform_domain(&actor(forge_auth::TenantBinding::tenant("t1"), false))
        .expect_err("tenant domain must not reach the deployment console");
    assert!(matches!(err, WebError::Forbidden(ref code) if code == "platform_domain_required"));
}

#[test]
fn global_domain_is_allowed() {
    require_platform_domain(&actor(forge_auth::TenantBinding::Global, false))
        .expect("platform domain passes the domain gate");
}

#[test]
fn super_admin_flag_does_not_bypass_the_domain_gate() {
    let err = require_platform_domain(&actor(forge_auth::TenantBinding::tenant("t1"), true))
        .expect_err("the flag is authority, not a domain bypass");
    assert!(matches!(err, WebError::Forbidden(ref code) if code == "platform_domain_required"));
}

#[test]
fn tenant_filter_rejects_tenant_domain() {
    let mut params = BTreeMap::new();
    params.insert("tenant_id".to_string(), "t1".to_string());
    let err = tenant_filter(
        &actor(forge_auth::TenantBinding::tenant("t1"), false),
        &params,
    )
    .expect_err("tenant domain must not pass tenant_id");
    assert!(
        matches!(err, WebError::Forbidden(ref code) if code == "tenant_filter_not_allowed"),
        "{err:?}"
    );
}

#[test]
fn tenant_filter_accepts_platform_domain() {
    let mut params = BTreeMap::new();
    params.insert("tenant_id".to_string(), "t1".to_string());
    let filter = tenant_filter(&actor(forge_auth::TenantBinding::Global, false), &params)
        .expect("platform domain may narrow a tenant");
    assert_eq!(filter.as_deref(), Some("t1"));
}
