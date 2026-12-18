//! Tenant isolation contract: the tenant rules every handler shares.

use forge_auth::{CurrentUser, UserAccount, UserStatus};
use forge_kernel::core::{AttrMap, Identity, SINGLE_TENANT_ID, TENANT_CONTEXT_ATTR};
use forge_module_system::tenant::{
    access_filter, access_visible, actor_access, require_platform_admin, resolve_write_tenant,
    TenantAccess, TenantScope,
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

            is_super_admin: false,
        },
        identity: Identity {
            user_id: Some("u1".into()),
            entry: None,
            attrs,
            perm_version: 1,
        },

        tenant: forge_auth::TenantBinding::single_default(),
        product_id: None,
        effective_permissions: None,
    }
}

/// Platform operator: authority is the `is_super_admin` flag, never a
/// permission string (ADR-031 §5).
fn platform_actor(tenant: Option<&str>) -> CurrentUser {
    let mut actor = actor(&[], tenant);
    actor.user.is_super_admin = true;
    actor
}

const MULTI: TenantScope = TenantScope::Multi;

#[test]
fn single_mode_stamps_default() {
    let scope = TenantScope::Single;
    let access = actor_access(&actor(&[], None), &scope).unwrap();
    assert_eq!(access, Some(TenantAccess::Tenant(SINGLE_TENANT_ID.into())));
    assert!(access_visible(access.as_ref(), Some(SINGLE_TENANT_ID)));
    assert!(!access_visible(access.as_ref(), Some("a")));
    assert_eq!(
        resolve_write_tenant(&actor(&[], None), &scope, Some("a")).unwrap(),
        Some(SINGLE_TENANT_ID.into())
    );
    assert!(require_platform_admin(&actor(&[], None), &scope).is_ok());
}

#[test]
fn multi_mode_isolates_tenant_actors() {
    let access = actor_access(&actor(&["system.user.access"], Some("a")), &MULTI).unwrap();
    assert_eq!(access, Some(TenantAccess::Tenant("a".into())));
    assert!(access_visible(access.as_ref(), Some("a")));
    assert!(!access_visible(access.as_ref(), Some("b")));
    assert!(!access_visible(access.as_ref(), None));
    assert_eq!(access_filter(access.as_ref()), Some("a"));
}

#[test]
fn multi_mode_platform_admin_sees_all_until_context() {
    let admin = platform_actor(Some("default"));
    let access = actor_access(&admin, &MULTI).unwrap();
    assert_eq!(access, Some(TenantAccess::All));
    assert!(access_visible(access.as_ref(), Some("tenant-b")));
    assert_eq!(access_filter(access.as_ref()), None);
    assert_eq!(
        resolve_write_tenant(&admin, &MULTI, None).unwrap(),
        Some("default".into())
    );

    let mut contextual = platform_actor(Some("default"));
    contextual
        .user
        .attrs
        .insert(TENANT_CONTEXT_ATTR, "tenant-b");
    contextual
        .identity
        .attrs
        .insert(TENANT_CONTEXT_ATTR, "tenant-b");
    let access = actor_access(&contextual, &MULTI).unwrap();
    assert_eq!(access, Some(TenantAccess::Tenant("tenant-b".into())));
    assert_eq!(access_filter(access.as_ref()), Some("tenant-b"));
    assert_eq!(
        resolve_write_tenant(&contextual, &MULTI, None).unwrap(),
        Some("tenant-b".into())
    );
}

#[test]
fn multi_mode_requires_an_actor_tenant() {
    assert_eq!(
        format!(
            "{:?}",
            actor_access(&actor(&["system.user.access"], None), &MULTI).unwrap_err()
        ),
        format!("{:?}", WebError::Forbidden("tenant_required".into()))
    );
    // A permission-string wildcard is not platform authority: without the flag
    // the actor resolves exactly like any other tenant user (fail closed).
    assert!(actor_access(&actor(&["*"], None), &MULTI).is_err());
    assert!(matches!(
        actor_access(&platform_actor(None), &MULTI).unwrap(),
        Some(TenantAccess::All)
    ));
}

#[test]
fn multi_mode_platform_domain_without_flag_is_deployment_wide() {
    // A regular platform admin (no tenant memberships, no super flag) operates
    // deployment-wide; tenants are list filters, not a session context.
    let mut user = actor(&["system.session.access"], None);
    user.tenant = forge_auth::TenantBinding::Global;
    assert_eq!(
        actor_access(&user, &MULTI).unwrap(),
        Some(TenantAccess::All)
    );
}

#[test]
fn multi_mode_reserves_shared_writes_to_platform_admins() {
    assert!(require_platform_admin(&platform_actor(Some("a")), &MULTI).is_ok());
    assert!(require_platform_admin(&actor(&["*"], Some("a")), &MULTI).is_err());
    // A tenant-scoped operator holds the ordinary permission, not the wildcard.
    assert_eq!(
        format!(
            "{:?}",
            require_platform_admin(&actor(&["system.role.update"], Some("a")), &MULTI).unwrap_err()
        ),
        format!(
            "{:?}",
            WebError::Forbidden("platform_admin_required".into())
        )
    );
}
