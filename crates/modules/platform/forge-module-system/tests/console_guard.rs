//! Deployment-console gate: the platform domain is a session property, not a
//! permission code. Tenant-domain actors stay out even with the code; the super
//! admin flag never bypasses the domain gate on its own.

use forge_auth::{CurrentUser, UserAccount, UserStatus};
use forge_kernel::core::{AttrMap, Identity};
use forge_module_system::tenant::require_platform_domain;
use forge_web_axum::WebError;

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
        app_key: None,
    product_id: None,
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
