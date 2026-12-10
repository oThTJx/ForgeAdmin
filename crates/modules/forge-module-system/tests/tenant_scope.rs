//! Tenant isolation contract (Task 11): the tenant rules every handler shares.

use forge_auth::{CurrentUser, UserAccount, UserStatus};
use forge_kernel::core::{AttrMap, Identity};
use forge_module_system::tenant::{
    actor_tenant, require_platform_admin, tenant_visible, TenantScope,
};
use forge_web_axum::WebError;

fn actor(permissions: &[&str], tenant: Option<&str>) -> CurrentUser {
    let mut attrs = AttrMap::new();
    if let Some(tenant) = tenant {
        attrs.insert("tenant", tenant);
    }
    CurrentUser {
        session_id: "s1".into(),
        user: UserAccount {
            id: "u1".into(),
            username: "u1".into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: permissions.iter().map(|p| (*p).to_string()).collect(),
            perm_version: 1,
            deleted: false,
            attrs: attrs.clone(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
        },
        identity: Identity {
            user_id: Some("u1".into()),
            entry: None,
            attrs,
            perm_version: 1,
        },
    }
}

const ON: TenantScope = TenantScope { required: true };

#[test]
fn off_mode_allows_everything() {
    let scope = TenantScope { required: false };
    assert!(tenant_visible(&scope, None, Some("a")));
    assert!(tenant_visible(&scope, None, None));
    assert_eq!(actor_tenant(&actor(&[], None), &scope).unwrap(), None);
    assert!(require_platform_admin(&actor(&[], None), &scope).is_ok());
}

#[test]
fn required_mode_isolates_tenants() {
    let scope = TenantScope { required: true };
    assert!(tenant_visible(&scope, Some("a"), Some("a")));
    assert!(!tenant_visible(&scope, Some("a"), Some("b")));
    assert!(!tenant_visible(&scope, Some("a"), None));
    // An un-stamped row is invisible in *both* directions (fail closed).
    assert!(!tenant_visible(&scope, None, Some("a")));
    assert!(!tenant_visible(&scope, None, None));
}

#[test]
fn required_mode_requires_an_actor_tenant() {
    assert_eq!(
        actor_tenant(&actor(&["*"], Some("a")), &ON).unwrap(),
        Some("a".to_string())
    );
    assert_eq!(
        format!("{:?}", actor_tenant(&actor(&["*"], None), &ON).unwrap_err()),
        format!("{:?}", WebError::Forbidden("tenant_required".into()))
    );
}

#[test]
fn required_mode_reserves_shared_writes_to_platform_admins() {
    assert!(require_platform_admin(&actor(&["*"], Some("a")), &ON).is_ok());
    // A tenant-scoped operator holds the ordinary permission, not the wildcard.
    assert_eq!(
        format!(
            "{:?}",
            require_platform_admin(&actor(&["system.role.update"], Some("a")), &ON).unwrap_err()
        ),
        format!(
            "{:?}",
            WebError::Forbidden("platform_admin_required".into())
        )
    );
}
