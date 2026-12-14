//! Tenant isolation contract: the tenant rules every handler shares.

use forge_auth::{CurrentUser, UserAccount, UserStatus};
use forge_kernel::core::{AttrMap, Identity, TENANT_CONTEXT_ATTR};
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
    let access = actor_access(&actor(&[], None), &scope).unwrap();
    assert!(access.is_none());
    assert!(access_visible(access.as_ref(), Some("a")));
    assert!(access_visible(access.as_ref(), None));
    assert_eq!(
        resolve_write_tenant(&actor(&[], None), &scope, Some("a")).unwrap(),
        None
    );
    assert!(require_platform_admin(&actor(&[], None), &scope).is_ok());
}

#[test]
fn required_mode_isolates_tenant_actors() {
    let access = actor_access(&actor(&["system.user.access"], Some("a")), &ON).unwrap();
    assert_eq!(access, Some(TenantAccess::Tenant("a".into())));
    assert!(access_visible(access.as_ref(), Some("a")));
    assert!(!access_visible(access.as_ref(), Some("b")));
    assert!(!access_visible(access.as_ref(), None));
    assert_eq!(access_filter(access.as_ref()), Some("a"));
}

#[test]
fn required_mode_platform_admin_sees_all_until_context() {
    let admin = actor(&["*"], Some("default"));
    let access = actor_access(&admin, &ON).unwrap();
    assert_eq!(access, Some(TenantAccess::All));
    assert!(access_visible(access.as_ref(), Some("tenant-b")));
    assert_eq!(access_filter(access.as_ref()), None);
    assert_eq!(
        resolve_write_tenant(&admin, &ON, None).unwrap(),
        Some("default".into())
    );

    let mut contextual = actor(&["*"], Some("default"));
    contextual
        .user
        .attrs
        .insert(TENANT_CONTEXT_ATTR, "tenant-b");
    contextual
        .identity
        .attrs
        .insert(TENANT_CONTEXT_ATTR, "tenant-b");
    let access = actor_access(&contextual, &ON).unwrap();
    assert_eq!(access, Some(TenantAccess::Tenant("tenant-b".into())));
    assert_eq!(access_filter(access.as_ref()), Some("tenant-b"));
    assert_eq!(
        resolve_write_tenant(&contextual, &ON, None).unwrap(),
        Some("tenant-b".into())
    );
}

#[test]
fn required_mode_requires_an_actor_tenant() {
    assert_eq!(
        format!(
            "{:?}",
            actor_access(&actor(&["system.user.access"], None), &ON).unwrap_err()
        ),
        format!("{:?}", WebError::Forbidden("tenant_required".into()))
    );
    assert!(matches!(
        actor_access(&actor(&["*"], None), &ON).unwrap(),
        Some(TenantAccess::All)
    ));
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
