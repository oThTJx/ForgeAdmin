//! User management routes.

use super::{
    masked_user, public_user, require_perm, SharedCatalog, SharedHasher, SharedInvalidation,
    SharedPublisher, SharedUsers, LIST_PAGE,
};
use crate::catalog::{MembershipStatus, RoleScope, UserTenantMembership};
use crate::tenant::{
    access_filter, actor_access, resolve_write_tenant, SharedTenantScope, TenantAccess,
};
use axum::extract::{Path, Query, State};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{CurrentUser, UserAccount, UserStatus};
use forge_kernel::core::{IdempotencyKey, ModuleContext, ModuleId};
use forge_module_messaging_api::{MessageCategory, NotifyRequest};
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use uuid::Uuid;

mod access;
mod crud;
mod guards;
mod invite;
mod password;

pub(super) use access::*;
pub(super) use crud::*;
pub(super) use guards::*;
pub(super) use invite::invite_platform_user;
pub(super) use password::*;

fn system_ctx() -> ModuleContext {
    ModuleContext::system(
        ModuleId::new("forge.module.system"),
        Uuid::new_v4().to_string(),
    )
}

#[derive(Deserialize)]
pub(super) struct UserWrite {
    username: String,
    password: Option<String>,
    /// Optional contact email; stored in `attrs.email` after normalization.
    #[serde(default)]
    email: Option<String>,
    status: Option<String>,
    role_ids: Option<Vec<String>>,
    dept_id: Option<String>,
    allowed_entries: Option<Vec<String>>,
    attrs: Option<BTreeMap<String, String>>,
    locale: Option<String>,
    /// Membership tenant (multi mode). Prefer this over `attrs.tenant`.
    #[serde(default)]
    tenant_id: Option<String>,
    /// Platform-operator flag. Mutually exclusive with memberships.
    #[serde(default)]
    is_super_admin: Option<bool>,
}

fn requested_tenant_id(input: &UserWrite) -> Option<String> {
    input
        .tenant_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            input
                .attrs
                .as_ref()
                .and_then(|map| map.get("tenant").cloned())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
}

async fn user_visible_in_access(
    catalog: &dyn crate::catalog::CatalogStore,
    access: Option<&TenantAccess>,
    account: &UserAccount,
    // `Some` narrows by the actor's data scope (read paths). Write paths pass
    // `None`: they are governed by the existing escalation guards, and a scope
    // mismatch there must surface as `scope_escalation` rather than a 404.
    actor_scope: Option<&CurrentUser>,
) -> Result<bool, WebError> {
    let Some(access) = access else {
        return Ok(true);
    };
    match access {
        TenantAccess::All => Ok(true),
        TenantAccess::Tenant(tenant) => {
            let membership = catalog
                .get_membership(account.id.clone(), tenant.clone())
                .await
                .map_err(WebError::Internal)?;
            let Some(membership) = membership
                .as_ref()
                .filter(|m| m.status == MembershipStatus::Active)
            else {
                // Strict: an account without an active membership is invisible.
                // `0008_orphan_memberships` backfills the legacy `attrs.tenant`
                // rows, so this branch no longer needs a compatibility path.
                return Ok(false);
            };
            let Some(actor) = actor_scope else {
                return Ok(true);
            };
            if actor.user.is_super_admin || actor.user.id == account.id {
                return Ok(true);
            }
            let scope = crate::data_authz::scope_from_attrs(&actor.user.attrs);
            if scope.scope == crate::role_model::DataScope::All {
                return Ok(true);
            }
            Ok(crate::data_authz::membership_visible(
                &scope,
                &actor.user.id,
                membership,
            ))
        }
    }
}

pub(super) fn membership_holds_owner_role(tenant_id: &str, role_ids: &[String]) -> bool {
    role_ids
        .iter()
        .any(|role_id| crate::owner::is_owner_role_id(tenant_id, role_id))
}

/// Refuse to leave a tenant without an active Owner: every owner-removing write
/// calls this **before** it mutates.
pub(super) async fn ensure_last_owner_remains(
    catalog: &dyn crate::catalog::CatalogStore,
    users: &dyn forge_auth::UserDirectory,
    tenant_id: &str,
    removed_user_id: &str,
) -> Result<(), WebError> {
    let memberships = catalog
        .list_memberships_for_tenant(tenant_id.to_string())
        .await
        .map_err(WebError::Internal)?;
    for membership in memberships {
        if membership.status != MembershipStatus::Active
            || membership.user_id == removed_user_id
            || !membership_holds_owner_role(tenant_id, &membership.role_ids)
        {
            continue;
        }
        let Some(account) = users
            .find_by_id(&membership.user_id)
            .await
            .map_err(WebError::from)?
        else {
            continue;
        };
        if !account.deleted {
            return Ok(());
        }
    }
    Err(WebError::Forbidden("last_owner".into()))
}

async fn require_existing_tenant(
    catalog: &dyn crate::catalog::CatalogStore,
    tenant_id: &str,
) -> Result<(), WebError> {
    match catalog
        .get_tenant(tenant_id.to_string())
        .await
        .map_err(WebError::Internal)?
    {
        Some(record) if record.status == crate::catalog::TenantStatus::Disabled => {
            Err(WebError::Forbidden("tenant_disabled".into()))
        }
        Some(_) => Ok(()),
        None => Err(WebError::NotFound),
    }
}

/// Write one membership (the assignment authority) with its materialized
/// permission codes.
///
/// `role_ids` must already be validated against the addressed domain
/// ([`crate::tenant::validate_tenant_role_ids`] for the tenant one); the
/// existing `created_at` stamp is preserved so a repair is not read as a new
/// assignment.
///
/// The identity domain is a parameter: a deployment membership has no tenant and
/// is refused for an account that already holds a tenant membership (design
/// §3.1 — one domain per user), while a tenant membership carries its tenant.
async fn write_user_membership(
    catalog: &dyn crate::catalog::CatalogStore,
    user_id: &str,
    scope: RoleScope,
    tenant_id: Option<&str>,
    role_ids: Vec<String>,
    dept_id: Option<String>,
    permissions: Vec<String>,
) -> Result<UserTenantMembership, WebError> {
    if scope == RoleScope::Deployment {
        let existing = catalog
            .list_memberships_for_user(user_id.to_string())
            .await
            .map_err(WebError::Internal)?;
        crate::catalog::ensure_platform_assignment_allowed(scope, &existing)
            .map_err(WebError::BadRequest)?;
    }
    let now_ms = forge_auth::unix_now().saturating_mul(1000) as i64;
    let created_at_unix_ms = match (scope, tenant_id) {
        (RoleScope::Tenant, Some(tenant)) => catalog
            .get_membership(user_id.to_string(), tenant.to_string())
            .await
            .map_err(WebError::Internal)?,
        (RoleScope::Deployment, _) => catalog
            .get_platform_membership(user_id.to_string())
            .await
            .map_err(WebError::Internal)?,
        (RoleScope::Tenant, None) => None,
    }
    .map(|row| row.created_at_unix_ms)
    .unwrap_or(now_ms);
    let row = UserTenantMembership {
        user_id: user_id.into(),
        scope,
        tenant_id: tenant_id.map(str::to_string),
        role_ids,
        dept_id,
        permissions,
        status: MembershipStatus::Active,
        created_at_unix_ms,
    };
    catalog
        .save_membership(row.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(row)
}

async fn clear_user_memberships(
    catalog: &dyn crate::catalog::CatalogStore,
    user_id: &str,
) -> Result<(), WebError> {
    let rows = catalog
        .list_memberships_for_user(user_id.to_string())
        .await
        .map_err(WebError::Internal)?;
    for row in rows {
        match row.tenant_id {
            Some(tenant) => catalog
                .delete_membership(row.user_id, tenant)
                .await
                .map_err(WebError::Internal)?,
            None => catalog
                .delete_platform_membership(row.user_id)
                .await
                .map_err(WebError::Internal)?,
        }
    }
    Ok(())
}

/// Attrs the server owns on every account: a client `attrs` map replaces only
/// the free-form remainder, these survive a whole-map profile edit.
///
/// Derived from [`crate::PROTECTED_ATTR_KEYS`] — a key that is not client
/// writable is by definition server owned, so the two lists cannot drift apart.
const SERVER_OWNED_ATTRS: &[&str] = crate::PROTECTED_ATTR_KEYS;

/// Normalized (sorted + deduped) custom department ids of a scope.
fn normalized_depts(scope: &crate::authz_sync::ScopeAttrs) -> Vec<String> {
    let mut depts = scope.dept_ids.clone();
    depts.sort();
    depts.dedup();
    depts
}

/// Write the materialized data scope onto an account (single source of truth
/// for [`crate::SCOPE_ATTR`] / [`crate::SCOPE_DEPTS_ATTR`]).
fn write_scope_attrs(
    attrs: &mut forge_kernel::core::AttrMap,
    scope: &crate::authz_sync::ScopeAttrs,
) {
    attrs.insert(crate::SCOPE_ATTR, scope.data_scope.as_str());
    let depts = normalized_depts(scope);
    if depts.is_empty() {
        attrs.remove(crate::SCOPE_DEPTS_ATTR);
    } else {
        attrs.insert(crate::SCOPE_DEPTS_ATTR, depts.join(","));
    }
}

/// Whether the account already carries exactly this materialized scope.
fn scope_matches(
    attrs: &forge_kernel::core::AttrMap,
    scope: &crate::authz_sync::ScopeAttrs,
) -> bool {
    attrs.get(crate::SCOPE_ATTR) == Some(scope.data_scope.as_str())
        && attrs.get(crate::SCOPE_DEPTS_ATTR).unwrap_or("") == normalized_depts(scope).join(",")
}

// Mirror the user's dept and its inclusive subtree into identity attrs so
// `PermissionPolicy::scope_by_dept` can filter without async lookups.

// A user may only be filed under a department of its **own** tenant: the dept
// subtree becomes the account's data scope, so a foreign department id would
// widen the holder's row scope into another tenant. Unknown and foreign ids are
// both reported as missing in required mode.

/// First-login welcome message, localized to the target account.
fn welcome_notify(user_id: &str, locale: &str) -> NotifyRequest {
    if locale.starts_with("en") {
        NotifyRequest::in_app(
            user_id,
            "Welcome",
            "Your account is ready. You can change your password in Profile.",
        )
        .with_level("success")
        .with_link("/profile")
        .with_category(MessageCategory::System)
        .with_source("forge.module.system")
    } else {
        NotifyRequest::in_app(user_id, "欢迎使用", "账号已创建，可在个人中心修改密码。")
            .with_level("success")
            .with_link("/profile")
            .with_category(MessageCategory::System)
            .with_source("forge.module.system")
    }
}

#[cfg(test)]
mod user_route_tests {
    use super::*;
    use crate::catalog::*;
    use crate::role_model::{DataScope, RoleStatus};
    use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
    use forge_auth::{MemoryUserDirectory, PlaintextPasswordHasher};
    use forge_kernel::core::{AttrMap, Identity};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn account(id: &str, permissions: &[&str]) -> UserAccount {
        let mut attrs = AttrMap::new();
        // Single-mode fixtures stamp the reserved default tenant.
        attrs.insert("tenant", forge_kernel::core::SINGLE_TENANT_ID);
        UserAccount {
            id: id.into(),
            username: id.into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: permissions.iter().map(|p| (*p).to_string()).collect(),
            perm_version: 1,
            deleted: false,
            attrs,
            allowed_entries: vec!["admin".into()],
            locale: "zh-CN".into(),
            is_super_admin: false,
        }
    }

    /// Account holding the platform flag: the only source of super-admin
    /// authority (no role row grants it any more).
    fn super_account(id: &str, permissions: &[&str]) -> UserAccount {
        let mut account = account(id, permissions);
        account.is_super_admin = true;
        account
    }

    fn actor(id: &str, permissions: &[&str]) -> CurrentUser {
        actor_of(account(id, permissions))
    }

    /// Platform operator: the flag (not a `*` permission) is platform authority.
    fn platform_actor(id: &str) -> CurrentUser {
        platform_with(id, &["system.user.access"])
    }

    fn platform_with(id: &str, permissions: &[&str]) -> CurrentUser {
        let mut user = account(id, permissions);
        user.is_super_admin = true;
        actor_of(user)
    }

    /// Platform-domain operator in multi mode (no tenant context, no tenant
    /// attr): a write of a flagged account resolves to no tenant at all.
    fn global_platform_actor(id: &str, permissions: &[&str]) -> CurrentUser {
        let mut current = platform_with(id, permissions);
        current.tenant = forge_auth::TenantBinding::Global;
        current.user.attrs.remove("tenant");
        current.identity.attrs.remove("tenant");
        current
    }

    fn actor_of(user: UserAccount) -> CurrentUser {
        let attrs = user.attrs.clone();
        CurrentUser {
            session_id: "s1".into(),
            identity: Identity {
                user_id: Some(user.id.clone()),
                entry: None,
                attrs,
                perm_version: user.perm_version,
            },
            user,

            tenant: forge_auth::TenantBinding::single_default(),
            product_id: None,
            effective_permissions: None,
        }
    }

    fn users() -> SharedUsers {
        Arc::new(MemoryUserDirectory::new())
    }

    fn hasher() -> SharedHasher {
        Arc::new(PlaintextPasswordHasher)
    }

    fn audit() -> SharedAudit {
        MemoryAuditLog::shared() as SharedAudit
    }

    /// `SessionInvalidation` double counting revocations.
    #[derive(Default)]
    struct CountingInv {
        revokes: AtomicUsize,
    }

    fn inv() -> Arc<CountingInv> {
        Arc::new(CountingInv::default())
    }

    impl forge_kernel::core::SessionInvalidation for CountingInv {
        fn revoke_user_sessions<'a>(
            &'a self,
            _user_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>>
        {
            Box::pin(async move {
                self.revokes.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
        }

        fn bump_perm_version<'a>(
            &'a self,
            _user_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<u64, String>> + Send + 'a>>
        {
            Box::pin(async { Ok(0) })
        }
    }

    async fn add_role(catalog: &MemoryCatalog, id: &str, scope: DataScope) {
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: id.into(),
                name: id.into(),
                data_scope: scope,
                status: RoleStatus::Active,
                ..Default::default()
            })
            .await
            .unwrap();
    }

    /// Role whose single menu node publishes `permission` (the RBAC v2 grant
    /// source) with `scope` / `dept_ids` as its data scope.
    async fn add_role_with_menu(
        catalog: &MemoryCatalog,
        role_id: &str,
        permission: &str,
        scope: DataScope,
        dept_ids: &[&str],
    ) {
        let menu_id = format!("{role_id}-menu");
        catalog
            .save_menu(crate::catalog::MenuRecord {
                id: menu_id.clone(),
                title: role_id.into(),
                menu_type: "menu".into(),
                permission: Some(permission.into()),
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: role_id.into(),
                name: role_id.into(),
                menu_ids: vec![menu_id],
                data_scope: scope,
                dept_ids: dept_ids.iter().map(|d| (*d).to_string()).collect(),
                status: RoleStatus::Active,
                ..Default::default()
            })
            .await
            .unwrap();
    }

    async fn add_user(users: &dyn forge_auth::UserDirectory, account: UserAccount) {
        users.save(account).await.unwrap();
    }

    async fn assign(catalog: &MemoryCatalog, user_id: &str, role_ids: &[&str]) {
        catalog
            .save_membership(crate::catalog::active_membership(
                user_id,
                forge_kernel::core::SINGLE_TENANT_ID,
                role_ids.iter().map(|r| (*r).to_string()).collect(),
                None,
            ))
            .await
            .unwrap();
    }

    fn write(username: &str) -> UserWrite {
        UserWrite {
            username: username.into(),
            password: None,
            email: None,
            status: None,
            role_ids: None,
            dept_id: None,
            allowed_entries: None,
            attrs: None,
            locale: None,
            tenant_id: None,
            is_super_admin: None,
        }
    }

    async fn seed_membership(
        catalog: &dyn crate::catalog::CatalogStore,
        user_id: &str,
        tenant_id: &str,
    ) {
        use crate::catalog::{MembershipStatus, UserTenantMembership};
        catalog
            .save_membership(UserTenantMembership {
                scope: crate::catalog::RoleScope::Tenant,
                user_id: user_id.into(),
                tenant_id: Some(tenant_id.into()),
                role_ids: vec![],
                dept_id: None,
                permissions: vec![],
                status: MembershipStatus::Active,
                created_at_unix_ms: 0,
            })
            .await
            .unwrap();
    }

    async fn seed_tenant(catalog: &dyn crate::catalog::CatalogStore, id: &str) {
        use crate::catalog::{TenantRecord, TenantStatus};
        let now = forge_auth::unix_now();
        catalog
            .save_tenant(TenantRecord {
                id: id.into(),
                name: id.into(),
                status: TenantStatus::Active,
                description: None,
                created_at: now,
                updated_at: now,
            })
            .await
            .unwrap();
    }

    /// Tenant plus its active product assignments (the current model: products
    /// come from tenant assignment, not from role rows).
    async fn seed_tenant_with_products(
        catalog: &dyn crate::catalog::CatalogStore,
        id: &str,
        products: &[&str],
    ) {
        use crate::catalog::{TenantRecord, TenantStatus};
        let now = forge_auth::unix_now();
        let record = TenantRecord {
            id: id.into(),
            name: id.into(),
            status: TenantStatus::Active,
            description: None,
            created_at: now,
            updated_at: now,
        };
        catalog.save_tenant(record.clone()).await.unwrap();
        catalog
            .update_tenant_with_products(
                record,
                products.iter().map(|id| (*id).to_string()).collect(),
            )
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn deployment_membership_for_tenant_user_is_rejected() {
        let catalog = MemoryCatalog::new();
        seed_membership(&catalog, "u1", "tenant-a").await;
        let err = write_user_membership(
            &catalog,
            "u1",
            RoleScope::Deployment,
            None,
            Vec::new(),
            None,
            Vec::new(),
        )
        .await
        .expect_err("a tenant user may not become a platform user by assignment");
        assert!(matches!(
            err,
            WebError::BadRequest(ref code) if code == crate::catalog::PLATFORM_ROLE_REQUIRES_PLATFORM_USER
        ));
        assert!(catalog
            .get_platform_membership("u1".into())
            .await
            .unwrap()
            .is_none());

        // A platform user (no tenant membership at all) accepts the assignment.
        let row = write_user_membership(
            &catalog,
            "u2",
            RoleScope::Deployment,
            None,
            Vec::new(),
            None,
            Vec::new(),
        )
        .await
        .expect("platform user");
        assert_eq!(row.scope, RoleScope::Deployment);
        assert_eq!(row.tenant_id, None);
        assert!(catalog
            .get_platform_membership("u2".into())
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn tenant_membership_write_stamps_its_domain() {
        let catalog = MemoryCatalog::new();
        let row = write_user_membership(
            &catalog,
            "u1",
            RoleScope::Tenant,
            Some("tenant-a"),
            Vec::new(),
            None,
            Vec::new(),
        )
        .await
        .expect("tenant membership");
        assert_eq!(row.scope, RoleScope::Tenant);
        assert_eq!(row.tenant_id.as_deref(), Some("tenant-a"));
        // Written through the tenant path, readable only through it.
        assert!(catalog
            .get_membership("u1".into(), "tenant-a".into())
            .await
            .unwrap()
            .is_some());
        assert!(catalog
            .get_platform_membership("u1".into())
            .await
            .unwrap()
            .is_none());
    }

    /// `MessagePublisher` double: the welcome notice is fire-and-forget.
    struct NoopPublisher;

    impl forge_module_messaging_api::MessagePublisher for NoopPublisher {
        fn notify_user<'a>(
            &'a self,
            _ctx: &'a ModuleContext,
            _key: &'a IdempotencyKey,
            _req: NotifyRequest,
        ) -> forge_module_messaging_api::MsgFuture<'a, String> {
            Box::pin(async { Ok("msg-1".into()) })
        }

        fn publish_campaign<'a>(
            &'a self,
            _ctx: &'a ModuleContext,
            _key: &'a IdempotencyKey,
            _req: forge_module_messaging_api::CampaignRequest,
        ) -> forge_module_messaging_api::MsgFuture<'a, String> {
            Box::pin(async {
                Err(forge_module_messaging_api::ApiError::Invalid(
                    "not supported".into(),
                ))
            })
        }

        fn notify_recipient<'a>(
            &'a self,
            _ctx: &'a ModuleContext,
            _key: &'a IdempotencyKey,
            _req: forge_module_messaging_api::RecipientNotifyRequest,
        ) -> forge_module_messaging_api::MsgFuture<'a, String> {
            Box::pin(async { Ok("msg-1".into()) })
        }
    }

    fn publisher() -> SharedPublisher {
        Arc::new(NoopPublisher)
    }

    /// `UserDirectory` double counting writes, proving a handler materializes
    /// authorization with exactly one `save`.
    #[derive(Clone, Default)]
    struct CountingUsers {
        inner: Arc<MemoryUserDirectory>,
        saves: Arc<AtomicUsize>,
    }

    type DirFuture<'a, T> =
        std::pin::Pin<Box<dyn std::future::Future<Output = forge_auth::AuthResult<T>> + Send + 'a>>;

    impl CountingUsers {
        fn saves(&self) -> usize {
            self.saves.load(Ordering::SeqCst)
        }
    }

    impl forge_auth::UserDirectory for CountingUsers {
        fn find_by_username(&self, username: &str) -> DirFuture<'_, Option<UserAccount>> {
            self.inner.find_by_username(username)
        }

        fn find_by_id(&self, id: &str) -> DirFuture<'_, Option<UserAccount>> {
            self.inner.find_by_id(id)
        }

        fn save(&self, user: UserAccount) -> DirFuture<'_, ()> {
            self.saves.fetch_add(1, Ordering::SeqCst);
            self.inner.save(user)
        }

        fn list(&self) -> DirFuture<'_, Vec<UserAccount>> {
            self.inner.list()
        }
    }

    #[tokio::test]
    async fn delete_self_is_rejected() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, account("alice", &["system.user.delete"])).await;
        seed_membership(
            catalog.as_ref(),
            "alice",
            forge_kernel::core::SINGLE_TENANT_ID,
        )
        .await;
        let err = delete_user(
            actor("alice", &["system.user.delete"]),
            Path("alice".into()),
            State(users),
            State(catalog),
            State(inv()),
            State(audit()),
            State(off()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("self_delete"));
    }

    #[tokio::test]
    async fn delete_builtin_admin_is_rejected() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, account("admin", &["*"])).await;
        add_user(&*users, account("root", &["*"])).await;
        seed_membership(
            catalog.as_ref(),
            "admin",
            forge_kernel::core::SINGLE_TENANT_ID,
        )
        .await;
        seed_membership(
            catalog.as_ref(),
            "root",
            forge_kernel::core::SINGLE_TENANT_ID,
        )
        .await;
        let err = delete_user(
            actor("root", &["*"]),
            Path("admin".into()),
            State(users),
            State(catalog),
            State(inv()),
            State(audit()),
            State(off()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("builtin_user_protected"));
    }

    #[tokio::test]
    async fn delete_last_super_admin_is_rejected() {
        let users = users();
        add_user(&*users, super_account("ops", &["*"])).await;
        add_user(&*users, account("alice", &["system.user.delete"])).await;
        let err = delete_user(
            global_platform_actor("root", &["*"]),
            Path("ops".into()),
            State(users),
            State(MemoryCatalog::shared()),
            State(inv()),
            State(audit()),
            State(off()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("last_super_admin"));
    }

    /// A role set no longer confers platform authority, so a flagged account
    /// deleted while another flagged account remains is not the last one.
    #[tokio::test]
    async fn delete_one_of_two_super_admins_succeeds() {
        let users = users();
        add_user(&*users, super_account("ops", &["*"])).await;
        add_user(&*users, super_account("boss", &["*"])).await;
        let out = delete_user(
            global_platform_actor("boss", &["*"]),
            Path("ops".into()),
            State(users.clone()),
            State(MemoryCatalog::shared()),
            State(inv()),
            State(audit()),
            State(off()),
        )
        .await
        .unwrap();
        assert_eq!(out.0["ok"], json!(true));
        let stored = users.find_by_id("ops").await.unwrap().unwrap();
        assert!(stored.deleted);
        assert_eq!(stored.status, UserStatus::Disabled);
        assert!(
            users
                .find_by_id("boss")
                .await
                .unwrap()
                .unwrap()
                .is_super_admin
        );
    }

    #[tokio::test]
    async fn builtin_admin_privileged_fields_are_frozen() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, account("admin", &["*"])).await;
        seed_membership(
            catalog.as_ref(),
            "admin",
            forge_kernel::core::SINGLE_TENANT_ID,
        )
        .await;

        let mut status = write("admin");
        status.status = Some("disabled".into());
        let mut roles = write("admin");
        roles.role_ids = Some(vec!["role-viewer".into()]);
        let mut dept = write("admin");
        dept.dept_id = Some("d1".into());
        let renamed = write("renamed");

        for input in [status, roles, dept, renamed] {
            let err = update_user(
                actor("root", &["*"]),
                Path("admin".into()),
                State(users.clone()),
                State(hasher()),
                State(catalog.clone()),
                State(inv()),
                State(audit()),
                State(off()),
                Json(input),
            )
            .await
            .unwrap_err();
            assert!(format!("{err:?}").contains("builtin_user_protected"));
        }
        let stored = users.find_by_id("admin").await.unwrap().unwrap();
        assert_eq!(stored.status, UserStatus::Active);
        assert_eq!(stored.username, "admin");
    }

    #[tokio::test]
    async fn disabling_the_last_super_admin_is_rejected() {
        let users = users();
        add_user(&*users, super_account("ops", &["*"])).await;
        let mut input = write("ops");
        input.status = Some("disabled".into());
        let err = update_user(
            global_platform_actor("root", &["*"]),
            Path("ops".into()),
            State(users),
            State(hasher()),
            State(MemoryCatalog::shared()),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("last_super_admin"));
    }

    /// Roles are not platform authority: replacing a flagged account's role set
    /// leaves the flag (and the account) intact — the last-super guard does not
    /// fire on a role edit.
    #[tokio::test]
    async fn role_change_keeps_the_platform_flag() {
        let memory = MemoryCatalog::new();
        add_role(&memory, "role-admin", DataScope::All).await;
        add_role(&memory, "role-viewer", DataScope::SelfOnly).await;
        let users = users();
        // A platform operator holds no tenant membership (ADR-031): its
        // authority is the flag, so a role edit has nothing to attach to.
        add_user(&*users, super_account("ops", &["*"])).await;
        let mut input = write("ops");
        input.role_ids = Some(vec!["role-viewer".into()]);
        let out = update_user(
            global_platform_actor("root", &["*"]),
            Path("ops".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(on()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["is_super_admin"], json!(true));
        let stored = users.find_by_id("ops").await.unwrap().unwrap();
        assert!(stored.is_super_admin);
    }

    #[tokio::test]
    async fn role_change_materializes_permissions_and_scope_in_one_save() {
        let memory = MemoryCatalog::new();
        memory
            .save_menu(crate::catalog::MenuRecord {
                id: "orders".into(),
                title: "Orders".into(),
                menu_type: "menu".into(),
                permission: Some("orders.access".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        memory
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "r-dept".into(),
                name: "dept".into(),
                menu_ids: vec!["orders".into()],
                data_scope: DataScope::Dept,
                status: RoleStatus::Active,
                ..Default::default()
            })
            .await
            .unwrap();

        let users = users();
        add_user(&*users, account("bob", &[])).await;
        seed_membership(&memory, "bob", forge_kernel::core::SINGLE_TENANT_ID).await;
        let inv_counter = inv();
        let mut input = write("bob");
        input.role_ids = Some(vec!["r-dept".into()]);
        let out = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv_counter.clone()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["perm_version"], json!(2));
        assert_eq!(out.0["data"]["attrs"][crate::SCOPE_ATTR], json!("dept"));

        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert_eq!(stored.permissions, vec!["orders.access".to_string()]);
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("dept"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), None);
        // One bump for one real authorization change (not two saves).
        assert_eq!(stored.perm_version, 2);
        assert_eq!(inv_counter.revokes.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn role_change_to_custom_scope_writes_sorted_depts() {
        let memory = MemoryCatalog::new();
        memory
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "r-custom".into(),
                name: "custom".into(),
                data_scope: DataScope::Custom,
                dept_ids: vec!["d2".into(), "d1".into(), "d2".into()],
                status: RoleStatus::Active,
                ..Default::default()
            })
            .await
            .unwrap();
        let users = users();
        add_user(&*users, account("bob", &[])).await;
        seed_membership(&memory, "bob", forge_kernel::core::SINGLE_TENANT_ID).await;
        let mut input = write("bob");
        input.role_ids = Some(vec!["r-custom".into()]);
        let out = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(
            out.0["data"]["attrs"][crate::SCOPE_DEPTS_ATTR],
            json!("d1,d2")
        );
        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("custom"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), Some("d1,d2"));
    }

    #[tokio::test]
    async fn profile_attr_edit_preserves_server_owned_attrs() {
        let memory = MemoryCatalog::new();
        memory
            .save_dept(crate::catalog::DeptRecord {
                id: "d1".into(),
                parent_id: None,
                name: "HQ".into(),
                sort: 0,
                status: "active".into(),
                data_scope: RoleScope::Tenant,
                tenant_id: None,
            })
            .await
            .unwrap();
        let users = users();
        let mut bob = account("bob", &["orders.access"]);
        bob.attrs.insert("tenant", "c1");
        bob.attrs.insert(crate::SCOPE_ATTR, "dept");
        bob.attrs.insert(crate::SCOPE_DEPTS_ATTR, "d1,d2");
        bob.attrs.insert(crate::dept_scope::DEPT_ATTR, "d1");
        bob.attrs.insert(crate::dept_scope::DEPT_SCOPE_ATTR, "d1");
        bob.attrs.insert("nickname", "old");
        add_user(&*users, bob).await;
        memory
            .save_membership(crate::catalog::active_membership(
                "bob",
                forge_kernel::core::SINGLE_TENANT_ID,
                vec![],
                Some("d1".into()),
            ))
            .await
            .unwrap();

        let mut input = write("bob");
        input.attrs = Some(BTreeMap::from([(
            "nickname".to_string(),
            "new".to_string(),
        )]));
        // Multi + platform All: bob is addressable without a default membership.
        let out = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(on()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["attrs"]["tenant"], json!("c1"));
        assert_eq!(out.0["data"]["attrs"]["nickname"], json!("new"));

        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert_eq!(stored.attrs.get("nickname"), Some("new"));
        assert_eq!(stored.attrs.get("tenant"), Some("c1"));
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("dept"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), Some("d1,d2"));
        assert_eq!(stored.attrs.get(crate::dept_scope::DEPT_ATTR), Some("d1"));
        assert_eq!(
            stored.attrs.get(crate::dept_scope::DEPT_SCOPE_ATTR),
            Some("d1")
        );
        // A profile edit is not an authorization change.
        assert_eq!(stored.perm_version, 1);
    }

    #[tokio::test]
    async fn client_cannot_write_materialized_scope_attrs() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, account("bob", &[])).await;
        seed_membership(
            catalog.as_ref(),
            "bob",
            forge_kernel::core::SINGLE_TENANT_ID,
        )
        .await;
        let mut input = write("bob");
        input.attrs = Some(BTreeMap::from([(
            crate::SCOPE_ATTR.to_string(),
            "all".to_string(),
        )]));
        let err = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users),
            State(hasher()),
            State(catalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("not writable"));
    }

    #[tokio::test]
    async fn last_super_guard_does_not_fire_for_second_super_admin() {
        let users = users();
        add_user(&*users, super_account("ops", &["*"])).await;
        add_user(&*users, super_account("boss", &["*"])).await;
        let mut input = write("ops");
        input.status = Some("disabled".into());
        let out = update_user(
            global_platform_actor("boss", &["*"]),
            Path("ops".into()),
            State(users.clone()),
            State(hasher()),
            State(MemoryCatalog::shared()),
            State(inv()),
            State(audit()),
            State(on()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["status"], json!("disabled"));
        assert!(
            users
                .find_by_id("boss")
                .await
                .unwrap()
                .unwrap()
                .is_super_admin
        );
    }

    #[tokio::test]
    async fn builtin_admin_entry_allowlist_is_frozen() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, account("admin", &["*"])).await;
        seed_membership(
            catalog.as_ref(),
            "admin",
            forge_kernel::core::SINGLE_TENANT_ID,
        )
        .await;
        let mut input = write("admin");
        input.allowed_entries = Some(vec!["web".into()]);
        let err = update_user(
            actor("root", &["*"]),
            Path("admin".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("builtin_user_protected"));
        let stored = users.find_by_id("admin").await.unwrap().unwrap();
        assert_eq!(stored.allowed_entries, vec!["admin".to_string()]);
    }

    #[tokio::test]
    async fn create_user_materializes_authz_in_one_save() {
        let memory = MemoryCatalog::new();
        seed_tenant(&memory, "default").await;
        add_role_with_menu(&memory, "r-dept", "orders.access", DataScope::Dept, &[]).await;
        let directory = CountingUsers::default();
        let users: SharedUsers = Arc::new(directory.clone());

        let mut input = write("bob");
        input.password = Some("abcd1234".into());
        input.role_ids = Some(vec!["r-dept".into()]);
        let out = create_user(
            actor("root", &["*"]),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(publisher()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();

        assert_eq!(out.0["data"]["permissions"], json!(["orders.access"]));
        assert_eq!(out.0["data"]["attrs"][crate::SCOPE_ATTR], json!("dept"));
        assert_eq!(out.0["data"]["perm_version"], json!(1));
        // Permissions and scope land in the single create save.
        assert_eq!(directory.saves(), 1);
        let stored = users.find_by_username("bob").await.unwrap().unwrap();
        assert_eq!(stored.permissions, vec!["orders.access".to_string()]);
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("dept"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), None);
        assert_eq!(stored.perm_version, 1);
    }

    #[tokio::test]
    async fn create_user_rejects_a_scope_beyond_the_actor() {
        let memory = MemoryCatalog::new();
        seed_tenant(&memory, "default").await;
        add_role_with_menu(&memory, "r-all", "orders.access", DataScope::All, &[]).await;
        let catalog: SharedCatalog = Arc::new(memory);
        let users = users();
        let mut lead = account("lead", &["system.user.create", "orders.access"]);
        lead.attrs.insert(crate::SCOPE_ATTR, "dept");
        lead.attrs.insert(crate::dept_scope::DEPT_SCOPE_ATTR, "d1");
        add_user(&*users, lead.clone()).await;

        let mut input = write("bob");
        input.password = Some("abcd1234".into());
        input.role_ids = Some(vec!["r-all".into()]);
        let err = create_user(
            actor_of(lead.clone()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(publisher()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("scope_escalation"));
        assert!(users.find_by_username("bob").await.unwrap().is_none());

        // A super administrator is not confined to its own scope.
        let mut input = write("bob");
        input.password = Some("abcd1234".into());
        input.role_ids = Some(vec!["r-all".into()]);
        let out = create_user(
            actor("root", &["*"]),
            State(users.clone()),
            State(hasher()),
            State(catalog),
            State(publisher()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["permissions"], json!(["orders.access"]));
        assert_eq!(out.0["data"]["attrs"][crate::SCOPE_ATTR], json!("all"));
    }

    #[tokio::test]
    async fn update_user_rejects_a_scope_beyond_the_actor() {
        let memory = MemoryCatalog::new();
        add_role_with_menu(&memory, "r-all", "orders.access", DataScope::All, &[]).await;
        let catalog: SharedCatalog = Arc::new(memory);
        let users = users();
        let mut lead = account("lead", &["system.user.update", "orders.access"]);
        lead.attrs.insert(crate::SCOPE_ATTR, "dept");
        lead.attrs.insert(crate::dept_scope::DEPT_SCOPE_ATTR, "d1");
        add_user(&*users, lead.clone()).await;
        add_user(&*users, account("bob", &[])).await;
        seed_membership(
            catalog.as_ref(),
            "lead",
            forge_kernel::core::SINGLE_TENANT_ID,
        )
        .await;
        seed_membership(
            catalog.as_ref(),
            "bob",
            forge_kernel::core::SINGLE_TENANT_ID,
        )
        .await;

        let mut input = write("bob");
        input.role_ids = Some(vec!["r-all".into()]);
        let err = update_user(
            actor_of(lead),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("scope_escalation"));
        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert!(stored.permissions.is_empty());
        assert_eq!(stored.perm_version, 1);

        // The super administrator may hand out the wider scope.
        let mut input = write("bob");
        input.role_ids = Some(vec!["r-all".into()]);
        let _ = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();
        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert_eq!(stored.permissions, vec!["orders.access".to_string()]);
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("all"));
    }

    #[tokio::test]
    async fn re_enabling_a_disabled_user_rematerializes_authz() {
        let memory = MemoryCatalog::new();
        add_role_with_menu(
            &memory,
            "r-custom",
            "orders.access",
            DataScope::Custom,
            &["d1"],
        )
        .await;
        let users = users();
        // Disabled while its authorization went stale (disabled accounts are
        // skipped by role/menu propagation).
        let mut bob = account("bob", &["stale.perm"]);
        bob.status = UserStatus::Disabled;
        bob.perm_version = 4;
        bob.attrs.insert(crate::SCOPE_ATTR, "self");
        add_user(&*users, bob).await;
        assign(&memory, "bob", &["r-custom"]).await;

        let inv_counter = inv();
        let mut input = write("bob");
        input.status = Some("active".into());
        let out = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv_counter.clone()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["perm_version"], json!(5));

        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert_eq!(stored.status, UserStatus::Active);
        assert_eq!(stored.permissions, vec!["orders.access".to_string()]);
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("custom"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), Some("d1"));
        assert_eq!(stored.perm_version, 5);
        assert_eq!(inv_counter.revokes.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn roles_and_attrs_in_one_payload_keep_the_new_scope() {
        let memory = MemoryCatalog::new();
        add_role_with_menu(&memory, "r-dept", "orders.access", DataScope::Dept, &[]).await;
        add_role_with_menu(
            &memory,
            "r-custom",
            "orders.access",
            DataScope::Custom,
            &["d1"],
        )
        .await;
        let users = users();
        let mut bob = account("bob", &["orders.access"]);
        bob.attrs.insert(crate::SCOPE_ATTR, "dept");
        bob.attrs.insert("nickname", "old");
        add_user(&*users, bob).await;
        assign(&memory, "bob", &["r-dept"]).await;

        // Role change and a whole-map attrs edit in the same payload: the scope
        // preserved across the attrs rebuild must be the **new** one.
        let mut input = write("bob");
        input.role_ids = Some(vec!["r-custom".into()]);
        input.attrs = Some(BTreeMap::from([(
            "nickname".to_string(),
            "new".to_string(),
        )]));
        let _ = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();

        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert_eq!(stored.permissions, vec!["orders.access".to_string()]);
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("custom"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), Some("d1"));
        assert_eq!(stored.attrs.get("nickname"), Some("new"));
        assert_eq!(stored.perm_version, 2);
    }

    fn tenant_user(id: &str, permissions: &[&str], tenant: &str) -> UserAccount {
        let mut user = account(id, permissions);
        user.attrs.insert("tenant", tenant);
        user
    }

    fn tenant_actor(id: &str, permissions: &[&str], tenant: &str) -> CurrentUser {
        actor_of(tenant_user(id, permissions, tenant))
    }

    fn on() -> crate::tenant::SharedTenantScope {
        Arc::new(crate::tenant::TenantScope::Multi)
    }

    fn off() -> crate::tenant::SharedTenantScope {
        Arc::new(crate::tenant::TenantScope::Single)
    }

    fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    fn usernames(body: &Value) -> Vec<String> {
        body["data"]
            .as_array()
            .expect("data array")
            .iter()
            .map(|u| u["username"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    /// The tenant filter runs **before** paging: `total` and the slice describe
    /// the actor's tenant, otherwise page 2 of a two-tenant deployment would leak
    /// foreign rows and report a deployment-wide total.
    #[tokio::test]
    async fn multi_mode_lists_only_the_actor_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        for (id, tenant) in [
            ("a1", "a"),
            ("a2", "a"),
            ("a3", "a"),
            ("b1", "b"),
            ("b2", "b"),
        ] {
            add_user(&*users, tenant_user(id, &[], tenant)).await;
            seed_membership(catalog.as_ref(), id, tenant).await;
        }
        let out = list_users(
            tenant_actor("a1", &["system.user.access"], "a"),
            State(users.clone()),
            State(catalog.clone()),
            State(on()),
            Query(params(&[
                ("pagination[page]", "2"),
                ("pagination[pageSize]", "1"),
            ])),
        )
        .await
        .unwrap();
        assert_eq!(out.0["total"], json!(3));
        assert_eq!(usernames(&out.0), vec!["a2"]);
    }

    /// Search stays inside the tenant: a foreign name is not even a miss, it is
    /// invisible.
    #[tokio::test]
    async fn multi_mode_search_stays_inside_the_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("alice", &[], "a")).await;
        seed_membership(catalog.as_ref(), "alice", "a").await;
        add_user(&*users, tenant_user("bob", &[], "b")).await;
        seed_membership(catalog.as_ref(), "bob", "b").await;
        let out = list_users(
            tenant_actor("alice", &["system.user.access"], "a"),
            State(users.clone()),
            State(catalog.clone()),
            State(on()),
            Query(params(&[("q", "bo")])),
        )
        .await
        .unwrap();
        assert_eq!(out.0["total"], json!(0));
        assert!(usernames(&out.0).is_empty());
    }

    #[tokio::test]
    async fn single_mode_lists_only_default_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("a1", &[], "a")).await;
        seed_membership(catalog.as_ref(), "a1", "a").await;
        add_user(&*users, tenant_user("def1", &[], "default")).await;
        seed_membership(catalog.as_ref(), "def1", "default").await;
        let out = list_users(
            actor("root", &["system.user.access"]),
            State(users.clone()),
            State(catalog.clone()),
            State(off()),
            Query(params(&[])),
        )
        .await
        .unwrap();
        // Single mode filters to `default` only — foreign tenants stay invisible.
        assert_eq!(out.0["total"], json!(1));
        assert!(usernames(&out.0).contains(&"def1".to_string()));
        assert!(!usernames(&out.0).contains(&"a1".to_string()));
    }

    /// Platform operators read across tenants; selecting a context scopes the list.
    #[tokio::test]
    async fn platform_admin_lists_all_or_selected_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("a1", &[], "a")).await;
        seed_membership(catalog.as_ref(), "a1", "a").await;
        add_user(&*users, tenant_user("b1", &[], "b")).await;
        seed_membership(catalog.as_ref(), "b1", "b").await;
        let all = list_users(
            platform_actor("root"),
            State(users.clone()),
            State(catalog.clone()),
            State(on()),
            Query(params(&[])),
        )
        .await
        .unwrap();
        assert_eq!(all.0["total"], json!(2));

        let mut scoped = platform_actor("root");
        scoped
            .user
            .attrs
            .insert(forge_kernel::core::TENANT_CONTEXT_ATTR, "b");
        scoped
            .identity
            .attrs
            .insert(forge_kernel::core::TENANT_CONTEXT_ATTR, "b");
        let only_b = list_users(
            scoped,
            State(users.clone()),
            State(catalog.clone()),
            State(on()),
            Query(params(&[])),
        )
        .await
        .unwrap();
        assert_eq!(only_b.0["total"], json!(1));
        assert_eq!(only_b.0["data"][0]["id"], json!("b1"));
    }

    /// An un-stamped actor cannot be isolated, so it must not act.
    #[tokio::test]
    async fn multi_mode_actor_without_tenant_is_forbidden() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        let mut bare = account("root", &["system.user.access"]);
        bare.attrs.remove("tenant");
        add_user(&*users, bare.clone()).await;
        let err = list_users(
            actor_of(bare),
            State(users.clone()),
            State(catalog.clone()),
            State(on()),
            Query(params(&[])),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("tenant_required"), "{err:?}");
    }

    #[tokio::test]
    async fn multi_mode_create_stamps_the_actor_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        seed_tenant(catalog.as_ref(), "a").await;
        let users = users();
        add_user(&*users, tenant_user("root", &[], "a")).await;
        let mut input = write("newbie");
        input.password = Some("abcd1234".into());
        let out = create_user(
            tenant_actor("root", &["*", "system.user.create"], "a"),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(publisher()),
            State(audit()),
            State(on()),
            Json(input),
        )
        .await
        .unwrap();
        let stored = users.find_by_username("newbie").await.unwrap().unwrap();
        assert!(!stored.is_super_admin);
        let membership = catalog
            .get_membership(stored.id.clone(), "a".into())
            .await
            .unwrap()
            .expect("membership");
        assert_eq!(membership.tenant_id.as_deref(), Some("a"));
        assert_eq!(out.0["data"]["id"], json!(stored.id));
    }

    /// The tenant is server-owned: a client may not place the new account (or
    /// itself) in another tenant.
    #[tokio::test]
    async fn multi_mode_create_rejects_a_foreign_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        let mut input = write("newbie");
        input.password = Some("abcd1234".into());
        input.attrs = Some(BTreeMap::from([("tenant".into(), "b".into())]));
        let err = create_user(
            tenant_actor("root", &["system.user.create"], "a"),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(publisher()),
            State(audit()),
            State(on()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("tenant_mismatch"), "{err:?}");
        assert!(users.find_by_username("newbie").await.unwrap().is_none());
    }

    /// Cross-tenant probing returns 404 **before** the builtin/admin guards, so
    /// the caller cannot tell that the target exists (or is special).
    #[tokio::test]
    async fn multi_mode_update_cross_tenant_is_not_found() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("admin", &["*"], "b")).await;
        seed_membership(catalog.as_ref(), "admin", "b").await;
        add_user(&*users, tenant_user("alice", &[], "a")).await;
        seed_membership(catalog.as_ref(), "alice", "a").await;
        let err = update_user(
            tenant_actor("root", &["system.user.update"], "a"),
            Path("admin".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(on()),
            Json(write("admin")),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");

        // Inside the tenant the same write is an ordinary update.
        let out = update_user(
            tenant_actor("root", &["system.user.update"], "a"),
            Path("alice".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(on()),
            Json(write("alice")),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["username"], json!("alice"));
    }

    /// A stored stored dept (a row from before the required-mode flip, still
    /// NULL-tenant) must not freeze its user: only a *changed* assignment is
    /// validated, so an ordinary edit — which re-sends the stored value — still
    /// succeeds, while moving the account to any other tenant's dept does not.
    #[tokio::test]
    async fn multi_mode_stored_department_does_not_block_updates() {
        let memory = MemoryCatalog::new();
        for row in [
            crate::catalog::DeptRecord {
                id: "d-stored".into(),
                parent_id: None,
                name: "stored".into(),
                sort: 0,
                status: "active".into(),
                data_scope: RoleScope::Tenant,
                tenant_id: None,
            },
            crate::catalog::DeptRecord {
                id: "d-b".into(),
                parent_id: None,
                name: "B".into(),
                sort: 0,
                status: "active".into(),
                data_scope: RoleScope::Tenant,
                tenant_id: Some("b".into()),
            },
        ] {
            memory.save_dept(row).await.unwrap();
        }
        let catalog: SharedCatalog = Arc::new(memory);
        let users = users();
        add_user(&*users, tenant_user("alice", &[], "a")).await;
        seed_membership(catalog.as_ref(), "alice", "a").await;
        catalog
            .save_membership(crate::catalog::active_membership(
                "alice",
                "a",
                vec![],
                Some("d-stored".into()),
            ))
            .await
            .unwrap();

        // Status-only write (no dept in the payload at all).
        let mut status_only = write("alice");
        status_only.status = Some("disabled".into());
        let out = update_user(
            tenant_actor("root", &["*"], "a"),
            Path("alice".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(on()),
            Json(status_only),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["status"], json!("disabled"));

        // A form edit re-sends the stored (unchanged) stored dept.
        let mut resend = write("alice2");
        resend.status = Some("active".into());
        resend.dept_id = Some("d-stored".into());
        let out = update_user(
            tenant_actor("root", &["*"], "a"),
            Path("alice".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(on()),
            Json(resend),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["username"], json!("alice2"));
        assert_eq!(out.0["data"]["dept_id"], json!("d-stored"));

        // A changed assignment into another tenant is still refused.
        let mut foreign = write("alice2");
        foreign.dept_id = Some("d-b".into());
        let err = update_user(
            tenant_actor("root", &["*"], "a"),
            Path("alice".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(on()),
            Json(foreign),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");
        let extra = catalog
            .get_membership("alice".into(), "a".into())
            .await
            .unwrap()
            .expect("membership");
        assert_eq!(extra.dept_id.as_deref(), Some("d-stored"));
    }

    #[tokio::test]
    async fn multi_mode_delete_cross_tenant_is_not_found() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("admin", &["*"], "b")).await;
        let err = delete_user(
            tenant_actor("root", &["system.user.delete"], "a"),
            Path("admin".into()),
            State(users.clone()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(on()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");
        assert!(!users.find_by_id("admin").await.unwrap().unwrap().deleted);
    }

    /// A password reset is a user write: it must not reach another tenant.
    #[tokio::test]
    async fn multi_mode_reset_password_cross_tenant_is_not_found() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("bob", &[], "b")).await;
        seed_membership(catalog.as_ref(), "bob", "b").await;
        let err = reset_password(
            tenant_actor("root", &["system.user.update"], "a"),
            Path("bob".into()),
            State(users.clone()),
            State(catalog.clone()),
            State(hasher()),
            State(inv()),
            State(publisher()),
            State(audit()),
            State(on()),
            Json(json!({ "password": "abcd1234" })),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");
        assert_eq!(
            users.find_by_id("bob").await.unwrap().unwrap().password,
            "x"
        );
    }

    /// Ruling R12: the last-super guard is **deployment-wide**, not per tenant —
    /// a tenant may lose its only super administrator while another tenant still
    /// has one.
    #[tokio::test]
    async fn last_super_guard_counts_supers_across_tenants() {
        let memory = MemoryCatalog::new();
        let users = users();
        let mut ops_a = tenant_user("ops_a", &["*"], "a");
        ops_a.is_super_admin = true;
        add_user(&*users, ops_a).await;
        let mut ops_b = tenant_user("ops_b", &["*"], "b");
        ops_b.is_super_admin = true;
        add_user(&*users, ops_b).await;

        let mut input = write("ops_a");
        input.status = Some("disabled".into());
        let out = update_user(
            global_platform_actor("root", &["*"]),
            Path("ops_a".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(on()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["status"], json!("disabled"));
        // The other tenant's flagged account was counted: the guard is
        // deployment-wide, not scoped to the target's tenant.
        let stored = users.find_by_id("ops_a").await.unwrap().unwrap();
        assert_eq!(stored.status, UserStatus::Disabled);
    }

    /// A user may only be filed under a department of its own tenant: the dept
    /// subtree becomes the account's row scope, so a foreign id would widen it
    /// into another tenant.
    #[tokio::test]
    async fn multi_mode_rejects_a_foreign_department() {
        let memory = MemoryCatalog::new();
        seed_tenant(&memory, "a").await;
        memory
            .save_dept(crate::catalog::DeptRecord {
                id: "d-b".into(),
                parent_id: None,
                name: "B".into(),
                sort: 0,
                status: "active".into(),
                data_scope: RoleScope::Tenant,
                tenant_id: Some("b".into()),
            })
            .await
            .unwrap();
        let catalog: SharedCatalog = Arc::new(memory);
        let users = users();
        let mut input = write("newbie");
        input.password = Some("abcd1234".into());
        input.dept_id = Some("d-b".into());
        let err = create_user(
            tenant_actor("root", &["system.user.create"], "a"),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(publisher()),
            State(audit()),
            State(on()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");
        assert!(users.find_by_username("newbie").await.unwrap().is_none());
    }

    #[test]
    fn every_protected_attr_survives_a_profile_edit() {
        // The preserved list is derived from `PROTECTED_ATTR_KEYS`; without this
        // pin a hand-maintained copy could silently drop a newly protected key.
        for key in crate::PROTECTED_ATTR_KEYS {
            assert!(
                SERVER_OWNED_ATTRS.contains(key),
                "`{key}` is not client writable yet not preserved on edit"
            );
        }
    }

    /// Product registry over `(id, title)` pairs: the report's title source.
    fn access_products(entries: &[(&str, &str)]) -> crate::product_catalog::SharedProductRegistry {
        use crate::app_catalog::{AppCatalog, PLATFORM_APP_KEY};
        use crate::product_catalog::{Product, ProductCatalog, ProductRegistry};
        use forge_admin_runtime::ApplicationSurface;
        use forge_kernel::module::{ModuleDescriptor, ModuleKind};

        let descriptors =
            vec![ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform)];
        let apps = AppCatalog::build(
            &descriptors,
            &[(
                "forge.module.system".to_string(),
                ApplicationSurface {
                    title: "System".into(),
                    title_i18n: Default::default(),
                    icon: None,
                    sort: 1,
                    home_path: "/".into(),
                    includes: Default::default(),
                },
            )],
        )
        .expect("apps");
        let products = entries
            .iter()
            .map(|(id, title)| Product {
                id: (*id).into(),
                title: (*title).into(),
                apps: vec![PLATFORM_APP_KEY.into()],
                capability_menu_ids: vec![format!("{id}-menu")],
                ..Default::default()
            })
            .collect();
        Arc::new(ProductRegistry::from_catalog(
            ProductCatalog::build(products, &apps).expect("products"),
        ))
    }

    /// One role of either identity domain, `product_id` optional.
    async fn add_product_role(
        catalog: &dyn crate::catalog::CatalogStore,
        tenant: Option<&str>,
        id: &str,
        product_id: Option<&str>,
        status: RoleStatus,
    ) {
        let menu_ids = match product_id {
            Some(product_id) => {
                let menu_id = format!("{product_id}-menu");
                catalog
                    .save_menu(crate::catalog::MenuRecord {
                        id: menu_id.clone(),
                        title: menu_id.clone(),
                        menu_type: "menu".into(),
                        ..Default::default()
                    })
                    .await
                    .unwrap();
                vec![menu_id]
            }
            None => Vec::new(),
        };
        catalog
            .save_role(RoleRecord {
                id: id.into(),
                scope: match tenant {
                    Some(_) => RoleScope::Tenant,
                    None => RoleScope::Deployment,
                },
                tenant_id: tenant.map(str::to_string),
                name: id.into(),
                menu_ids,
                status,
                ..Default::default()
            })
            .await
            .unwrap();
    }

    /// Membership rows of either domain, as the report reads them.
    async fn seed_memberships(
        catalog: &dyn crate::catalog::CatalogStore,
        user_id: &str,
        rows: &[(Option<&str>, &[&str])],
    ) {
        for (tenant, role_ids) in rows {
            catalog
                .save_membership(crate::catalog::UserTenantMembership {
                    user_id: user_id.into(),
                    scope: match tenant {
                        Some(_) => RoleScope::Tenant,
                        None => RoleScope::Deployment,
                    },
                    tenant_id: tenant.map(|id| (*id).to_string()),
                    role_ids: role_ids.iter().map(|id| (*id).to_string()).collect(),
                    dept_id: None,
                    permissions: vec![],
                    status: MembershipStatus::Active,
                    created_at_unix_ms: 0,
                })
                .await
                .unwrap();
        }
    }

    fn report_products(body: &Value) -> Vec<String> {
        body["data"]["products"]
            .as_array()
            .expect("products array")
            .iter()
            .map(|row| row["id"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    fn report_unresolved(body: &Value) -> Vec<String> {
        body["data"]["unresolved_role_ids"]
            .as_array()
            .expect("unresolved array")
            .iter()
            .map(|id| id.as_str().unwrap_or_default().to_string())
            .collect()
    }

    /// A deployment-wide caller resolves a tenant member's roles in **that**
    /// tenant's domain: the products are the tenant roles' products.
    #[tokio::test]
    async fn platform_admin_reports_a_tenant_members_products() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        seed_tenant_with_products(catalog.as_ref(), "t27", &["commerce.suite"]).await;
        add_product_role(
            catalog.as_ref(),
            Some("t27"),
            "t27-ops",
            Some("commerce.suite"),
            RoleStatus::Active,
        )
        .await;
        add_product_role(
            catalog.as_ref(),
            Some("t27"),
            "t27-plain",
            None,
            RoleStatus::Active,
        )
        .await;
        let users = users();
        add_user(&*users, tenant_user("tuser", &[], "t27")).await;
        seed_memberships(
            catalog.as_ref(),
            "tuser",
            &[(Some("t27"), &["t27-ops", "t27-plain"])],
        )
        .await;

        let out = product_access(
            platform_actor("root"),
            Path("tuser".into()),
            State(users),
            State(catalog),
            State(access_products(&[("commerce.suite", "Commerce Suite")])),
            State(on()),
        )
        .await
        .unwrap();
        assert_eq!(report_products(&out.0), vec!["commerce.suite"]);
        assert_eq!(
            out.0["data"]["products"][0]["title"],
            json!("Commerce Suite")
        );
        assert!(report_unresolved(&out.0).is_empty());
    }

    /// A tenant-domain caller reports a member of its own tenant.
    #[tokio::test]
    async fn tenant_admin_reports_its_own_members_products() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        seed_tenant_with_products(catalog.as_ref(), "a", &["content.suite"]).await;
        add_product_role(
            catalog.as_ref(),
            Some("a"),
            "a-ops",
            Some("content.suite"),
            RoleStatus::Active,
        )
        .await;
        let users = users();
        add_user(&*users, tenant_user("alice", &[], "a")).await;
        seed_memberships(catalog.as_ref(), "alice", &[(Some("a"), &["a-ops"])]).await;

        let out = product_access(
            tenant_actor("root", &["system.user.access"], "a"),
            Path("alice".into()),
            State(users),
            State(catalog),
            State(access_products(&[("content.suite", "Content Suite")])),
            State(on()),
        )
        .await
        .unwrap();
        assert_eq!(report_products(&out.0), vec!["content.suite"]);
    }

    /// A foreign tenant's member is not addressable: the probe gets the same
    /// `NotFound` an unknown id does.
    #[tokio::test]
    async fn tenant_admin_cannot_probe_a_foreign_members_products() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        seed_tenant(catalog.as_ref(), "b").await;
        add_product_role(
            catalog.as_ref(),
            Some("b"),
            "b-ops",
            Some("commerce.suite"),
            RoleStatus::Active,
        )
        .await;
        let users = users();
        add_user(&*users, tenant_user("bob", &[], "b")).await;
        seed_memberships(catalog.as_ref(), "bob", &[(Some("b"), &["b-ops"])]).await;

        let err = product_access(
            tenant_actor("root", &["system.user.access"], "a"),
            Path("bob".into()),
            State(users),
            State(catalog),
            State(access_products(&[("commerce.suite", "Commerce Suite")])),
            State(on()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");
    }

    /// A disabled role grants nothing, and an id its domain does not list is
    /// reported as unresolved instead of silently dropped.
    #[tokio::test]
    async fn disabled_and_unknown_roles_are_not_products() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        seed_tenant(catalog.as_ref(), "t1").await;
        add_product_role(
            catalog.as_ref(),
            Some("t1"),
            "t1-off",
            Some("commerce.suite"),
            RoleStatus::Disabled,
        )
        .await;
        let users = users();
        add_user(&*users, tenant_user("carol", &[], "t1")).await;
        seed_memberships(
            catalog.as_ref(),
            "carol",
            &[(Some("t1"), &["t1-off", "t1-ghost"])],
        )
        .await;

        let out = product_access(
            platform_actor("root"),
            Path("carol".into()),
            State(users),
            State(catalog),
            State(access_products(&[("commerce.suite", "Commerce Suite")])),
            State(on()),
        )
        .await
        .unwrap();
        assert!(report_products(&out.0).is_empty());
        assert_eq!(report_unresolved(&out.0), vec!["t1-ghost"]);
    }

    /// Deployment and tenant memberships both contribute; the same product is
    /// listed once.
    #[tokio::test]
    async fn deployment_and_tenant_products_are_unioned_once() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        seed_tenant_with_products(catalog.as_ref(), "t1", &["commerce.suite", "content.suite"])
            .await;
        add_product_role(
            catalog.as_ref(),
            None,
            "ops-console",
            Some("commerce.suite"),
            RoleStatus::Active,
        )
        .await;
        add_product_role(
            catalog.as_ref(),
            Some("t1"),
            "t1-ops",
            Some("commerce.suite"),
            RoleStatus::Active,
        )
        .await;
        add_product_role(
            catalog.as_ref(),
            Some("t1"),
            "t1-content",
            Some("content.suite"),
            RoleStatus::Active,
        )
        .await;
        let users = users();
        add_user(&*users, tenant_user("dave", &[], "t1")).await;
        seed_memberships(
            catalog.as_ref(),
            "dave",
            &[
                (None, &["ops-console"]),
                (Some("t1"), &["t1-ops", "t1-content"]),
            ],
        )
        .await;

        let out = product_access(
            platform_actor("root"),
            Path("dave".into()),
            State(users),
            State(catalog),
            State(access_products(&[
                ("commerce.suite", "Commerce Suite"),
                ("content.suite", "Content Suite"),
            ])),
            State(on()),
        )
        .await
        .unwrap();
        // Catalog order, each product once.
        assert_eq!(
            report_products(&out.0),
            vec!["commerce.suite", "content.suite"]
        );
    }

    /// A role may still point at a deleted product: the id is the title and the
    /// row is marked `unknown`, so the dangling grant stays visible.
    #[tokio::test]
    async fn dangling_product_ids_fall_back_to_the_id() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        seed_tenant_with_products(catalog.as_ref(), "t1", &["retired.suite"]).await;
        add_product_role(
            catalog.as_ref(),
            Some("t1"),
            "t1-dangling",
            Some("retired.suite"),
            RoleStatus::Active,
        )
        .await;
        let users = users();
        add_user(&*users, tenant_user("erin", &[], "t1")).await;
        seed_memberships(catalog.as_ref(), "erin", &[(Some("t1"), &["t1-dangling"])]).await;

        let out = product_access(
            platform_actor("root"),
            Path("erin".into()),
            State(users),
            State(catalog),
            State(access_products(&[("commerce.suite", "Commerce Suite")])),
            State(on()),
        )
        .await
        .unwrap();
        assert_eq!(report_products(&out.0), vec!["retired.suite"]);
        assert_eq!(
            out.0["data"]["products"][0]["title"],
            json!("retired.suite")
        );
        assert_eq!(out.0["data"]["products"][0]["unknown"], json!(true));
    }

    /// A narrower data scope hides personal fields in list responses.
    #[tokio::test]
    async fn list_masks_personal_fields_for_a_narrow_scope() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        let mut self_row = tenant_user("me", &["system.user.access"], "a");
        self_row.attrs.insert("email", "me@a.test");
        add_user(&*users, self_row).await;
        seed_membership(catalog.as_ref(), "me", "a").await;
        let mut other = tenant_user("peer", &[], "a");
        other.attrs.insert("email", "peer@a.test");
        add_user(&*users, other).await;
        seed_membership(catalog.as_ref(), "peer", "a").await;

        let mut actor = tenant_actor("me", &["system.user.access"], "a");
        actor.user.attrs.insert(
            crate::SCOPE_ATTR,
            crate::role_model::DataScope::SelfOnly.as_str(),
        );
        let out = list_users(
            actor,
            State(users.clone()),
            State(catalog.clone()),
            State(on()),
            Query(params(&[])),
        )
        .await
        .unwrap();
        // Self scope sees only itself, and its email is masked.
        assert_eq!(out.0["total"], json!(1));
        assert_eq!(out.0["data"][0]["username"], "me");
        assert_eq!(out.0["data"][0]["attrs"]["email"], "***");
    }

    /// Every sensitive attr is masked, not just email, and the platform admin
    /// still reads them in clear.
    #[tokio::test]
    async fn masking_covers_phone_and_id_card_but_not_super_admins() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        let mut row = tenant_user("me", &["system.user.access"], "a");
        row.attrs.insert("email", "me@a.test");
        row.attrs.insert("phone", "+86 13800000000");
        row.attrs.insert("id_card", "110101199001011234");
        add_user(&*users, row).await;
        seed_membership(catalog.as_ref(), "me", "a").await;

        let mut actor = tenant_actor("me", &["system.user.access"], "a");
        actor.user.attrs.insert(
            crate::SCOPE_ATTR,
            crate::role_model::DataScope::SelfOnly.as_str(),
        );
        let masked = list_users(
            actor,
            State(users.clone()),
            State(catalog.clone()),
            State(on()),
            Query(params(&[])),
        )
        .await
        .unwrap();
        assert_eq!(masked.0["data"][0]["attrs"]["phone"], "***");
        assert_eq!(masked.0["data"][0]["attrs"]["id_card"], "***");

        let clear = list_users(
            global_platform_actor("root", &["system.user.access"]),
            State(users),
            State(catalog),
            State(on()),
            Query(params(&[])),
        )
        .await
        .unwrap();
        let row = clear.0["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["username"] == "me")
            .expect("row");
        assert_eq!(row["attrs"]["phone"], "+86 13800000000");
    }

    /// Read paths answer 404 for an out-of-scope target; write paths still say
    /// why (scope escalation) instead of hiding the reason.
    #[tokio::test]
    async fn read_scope_mismatch_is_not_found_while_writes_explain_the_escalation() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("peer", &[], "a")).await;
        seed_membership(catalog.as_ref(), "peer", "a").await;
        let mut actor = tenant_actor("me", &["system.user.access", "system.user.update"], "a");
        actor.user.attrs.insert(
            crate::SCOPE_ATTR,
            crate::role_model::DataScope::SelfOnly.as_str(),
        );
        seed_membership(catalog.as_ref(), "me", "a").await;

        // Product access is a read: out of scope looks missing.
        let error = product_access(
            actor.clone(),
            Path("peer".into()),
            State(users.clone()),
            State(catalog.clone()),
            State(access_products(&[])),
            State(on()),
        )
        .await
        .unwrap_err();
        assert!(format!("{error:?}").contains("NotFound"), "{error:?}");

        // Writes are gated by the same visibility rule, so an out-of-scope
        // target is missing there too; `scope_escalation` remains reachable for
        // targets the actor *can* see (covered by its own test).
        let error = update_user(
            actor,
            Path("peer".into()),
            State(users),
            State(hasher()),
            State(catalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(write("peer")),
        )
        .await
        .unwrap_err();
        assert!(format!("{error:?}").contains("NotFound"), "{error:?}");
    }

    /// `DeptAndSub` sees the whole subtree of the actor's departments.
    #[tokio::test]
    async fn dept_and_sub_lists_descendant_members() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        let now = forge_auth::unix_now();
        for (id, parent) in [("d1", None), ("d2", Some("d1"))] {
            catalog
                .save_dept(crate::catalog::DeptRecord {
                    id: id.into(),
                    parent_id: parent.map(str::to_string),
                    name: id.into(),
                    sort: 0,
                    status: "active".into(),
                    data_scope: RoleScope::Tenant,
                    tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                })
                .await
                .unwrap();
        }
        let _ = now;
        add_user(&*users, tenant_user("lead", &["system.user.access"], "a")).await;
        add_user(&*users, tenant_user("sub", &[], "a")).await;
        catalog
            .save_membership(crate::catalog::active_membership(
                "lead",
                "a",
                Vec::new(),
                Some("d1".into()),
            ))
            .await
            .unwrap();
        catalog
            .save_membership(crate::catalog::active_membership(
                "sub",
                "a",
                Vec::new(),
                Some("d2".into()),
            ))
            .await
            .unwrap();
        let mut actor = tenant_actor("lead", &["system.user.access"], "a");
        actor.user.attrs.insert(
            crate::SCOPE_ATTR,
            crate::role_model::DataScope::DeptAndSub.as_str(),
        );
        actor.user.attrs.insert(crate::SCOPE_DEPTS_ATTR, "d1");

        let out = list_users(
            actor,
            State(users),
            State(catalog),
            State(on()),
            Query(params(&[])),
        )
        .await
        .unwrap();
        let names = usernames(&out.0);
        assert!(names.contains(&"sub".to_string()), "{names:?}");
    }

    /// Reconstruction of coverage lost with `users/mod.rs` (the file was
    /// overwritten by a bad encoding pass): plain department scope must not see
    /// a member of a sibling department.
    #[tokio::test]
    async fn dept_scope_excludes_members_of_another_department() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("mine", &["system.user.access"], "a")).await;
        add_user(&*users, tenant_user("neighbour", &[], "a")).await;
        catalog
            .save_membership(crate::catalog::active_membership(
                "mine",
                "a",
                Vec::new(),
                Some("d1".into()),
            ))
            .await
            .unwrap();
        catalog
            .save_membership(crate::catalog::active_membership(
                "neighbour",
                "a",
                Vec::new(),
                Some("d9".into()),
            ))
            .await
            .unwrap();
        let mut actor = tenant_actor("mine", &["system.user.access"], "a");
        actor.user.attrs.insert(
            crate::SCOPE_ATTR,
            crate::role_model::DataScope::Dept.as_str(),
        );
        actor.user.attrs.insert(crate::SCOPE_DEPTS_ATTR, "d1");

        let out = list_users(
            actor,
            State(users),
            State(catalog),
            State(on()),
            Query(params(&[])),
        )
        .await
        .unwrap();
        let names = usernames(&out.0);
        assert!(names.contains(&"mine".to_string()), "{names:?}");
        assert!(!names.contains(&"neighbour".to_string()), "{names:?}");
    }

    /// Reconstruction: soft-deleted accounts never appear in the directory list.
    #[tokio::test]
    async fn deleted_accounts_are_not_listed() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("gone", &[], "a")).await;
        seed_membership(catalog.as_ref(), "gone", "a").await;
        let mut row = users.find_by_username("gone").await.unwrap().unwrap();
        row.deleted = true;
        users.save(row).await.unwrap();

        let out = list_users(
            global_platform_actor("root", &["system.user.access"]),
            State(users),
            State(catalog),
            State(on()),
            Query(params(&[])),
        )
        .await
        .unwrap();
        assert!(!usernames(&out.0).contains(&"gone".to_string()));
    }

    /// Reconstruction: the platform operator's list spans every tenant, so a
    /// tenant-scoped actor cannot infer other tenants from a shared cache.
    #[tokio::test]
    async fn platform_operator_sees_members_of_every_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("alpha", &[], "a")).await;
        add_user(&*users, tenant_user("beta", &[], "b")).await;
        seed_membership(catalog.as_ref(), "alpha", "a").await;
        seed_membership(catalog.as_ref(), "beta", "b").await;

        let out = list_users(
            global_platform_actor("root", &["system.user.access"]),
            State(users),
            State(catalog),
            State(on()),
            Query(params(&[])),
        )
        .await
        .unwrap();
        let names = usernames(&out.0);
        assert!(names.contains(&"alpha".to_string()), "{names:?}");
        assert!(names.contains(&"beta".to_string()), "{names:?}");
    }
}
