//! Tenant registry: platform-operator CRUD for deployment tenants.
#![cfg_attr(not(feature = "platform-console"), allow(dead_code))]

use super::{require_perm, SharedCatalog, SharedInvalidation, SharedUsers};
use crate::app_catalog::SharedAppCatalog;
use crate::catalog::{CatalogStore, TenantRecord, TenantStatus};
use crate::product_catalog::SharedProductRegistry;
use crate::tenant::{SharedTenantScope, TenantScope};
use crate::tenant_lifecycle::{next_status, LifecycleAction};
use crate::tenant_provision::{provision_new_tenant, provisioned_root_dept_id};
use crate::platform_invite::SharedPlatformInviteLedger;
use super::SharedHasher;
use axum::extract::{Path, Query, State};
use axum::Json;
use forge_admin_runtime::{append_audit, AuditSink, SharedAudit};
use forge_auth::{CurrentUser, PasswordHasher, UserAccount, UserDirectory, UserStatus};
use uuid::Uuid;
use forge_kernel::core::{validate_tenant_id, SessionInvalidation, SINGLE_TENANT_ID};
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(super) fn require_platform_console(user: &CurrentUser) -> Result<(), WebError> {
    crate::tenant::require_platform_domain(user)
}

/// `POST /admin/tenants/{id}/export` — single-tenant archive (W7-4b).
///
/// The archive is built by `tenant_lifecycle::build_archive`, which drops rows
/// belonging to any other tenant even if a store returned them.
pub(super) async fn export_tenant(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.access")?;
    require_platform_console(&user)?;
    let tenant = catalog
        .get_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    let memberships = catalog
        .list_memberships_for_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?;
    let instances = catalog
        .list_tenant_product_instances(id.clone())
        .await
        .map_err(WebError::Internal)?;
    let (audit_rows, _total) = audit
        .query_page(
            &forge_admin_runtime::AuditFilter {
                data_scope: Some(forge_admin_runtime::AuditDataScope::Tenant),
                tenant_id: Some(id.clone()),
                ..Default::default()
            },
            0,
            10_000,
        )
        .await
        .map_err(WebError::Internal)?;
    let entitlements = catalog
        .list_entitlements_for_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?;
    let archive =
        crate::tenant_lifecycle::build_archive(id, memberships, instances, audit_rows, entitlements);
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.tenants",
        Some(&archive.tenant_id),
        "tenant.export",
        None,
        Some(json!({
            "memberships": archive.memberships.len(),
            "instances": archive.instances.len(),
            "audit": archive.audit.len(),
            "entitlements": archive.entitlements.len(),
        })),
    )
    .await?;
    Ok(Json(json!({
        "data": {
            "tenant": tenant,
            "plan": archive.plan,
            "memberships": archive.memberships,
            "instances": archive.instances,
            "audit": archive.audit,
            "entitlements": archive.entitlements,
        }
    })))
}

fn retention_days() -> u64 {
    std::env::var("FORGE_TENANT_RETENTION_DAYS")
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .filter(|days: &u64| *days > 0)
        .unwrap_or(30)
}

async fn apply_lifecycle(
    user: CurrentUser,
    id: String,
    action: LifecycleAction,
    catalog: SharedCatalog,
    audit: SharedAudit,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.update")?;
    require_platform_console(&user)?;
    let id =
        validate_tenant_id(id.trim()).map_err(|_| WebError::BadRequest("tenant_invalid".into()))?;
    let mut tenant = catalog
        .get_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    let now = forge_auth::unix_now();
    let next = next_status(tenant.status, action, now, retention_days())
        .map_err(|error| WebError::Conflict(error.as_str().into()))?;
    let before = serde_json::json!({ "status": tenant.status.as_str() });
    tenant.status = next;
    tenant.updated_at = now;
    catalog
        .save_tenant(tenant.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.tenants",
        Some(&id),
        format!("tenant.{}", action.as_str()).as_str(),
        Some(before),
        Some(json!({ "status": next.as_str() })),
    )
    .await?;
    Ok(Json(json!({ "data": tenant })))
}

#[cfg(test)]
mod lifecycle_http_tests {
    use super::*;
    use crate::catalog::{CatalogStore, MemoryCatalog, TenantStatus, TenantStore};
    use forge_admin_runtime::MemoryAuditLog;
    use forge_auth::{CurrentUser, UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity};
    use std::sync::Arc;

    fn operator() -> CurrentUser {
        CurrentUser {
            session_id: "sid".into(),
            user: UserAccount {
                id: "root".into(),
                username: "root".into(),
                password: "x".into(),
                status: UserStatus::Active,
                permissions: vec!["system.tenant.update".into()],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),
                is_super_admin: true,
            },
            identity: Identity::default(),
            tenant: forge_auth::TenantBinding::Global,
            product_id: None,
            effective_permissions: None,
        }
    }

    async fn catalog_with(id: &str) -> SharedCatalog {
        let catalog = MemoryCatalog::new();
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
        Arc::new(catalog)
    }

    #[tokio::test]
    async fn suspend_persists_the_status_and_audits_the_operator() {
        let catalog = catalog_with("t1").await;
        let audit = MemoryAuditLog::shared();
        let response = suspend_tenant(
            operator(),
            Path("t1".into()),
            State(catalog.clone()),
            State(audit.clone() as SharedAudit),
        )
        .await
        .unwrap();
        assert_eq!(response.0["data"]["status"], serde_json::json!("suspended"));
        let stored = catalog.get_tenant("t1".into()).await.unwrap().unwrap();
        assert_eq!(stored.status, TenantStatus::Suspended);
        assert!(audit
            .entries()
            .iter()
            .any(|entry| entry.action == "tenant.suspend"));
    }

    #[tokio::test]
    async fn an_invalid_transition_is_a_conflict() {
        let catalog = catalog_with("t1").await;
        let audit = MemoryAuditLog::shared();
        let error = cancel_delete_tenant(
            operator(),
            Path("t1".into()),
            State(catalog),
            State(audit as SharedAudit),
        )
        .await
        .unwrap_err();
        assert!(format!("{error:?}").contains("lifecycle_invalid_transition"));
    }
}

pub(super) async fn suspend_tenant(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    apply_lifecycle(user, id, LifecycleAction::Suspend, catalog, audit).await
}

pub(super) async fn resume_tenant(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    apply_lifecycle(user, id, LifecycleAction::Resume, catalog, audit).await
}

pub(super) async fn request_delete_tenant(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    apply_lifecycle(user, id, LifecycleAction::RequestDelete, catalog, audit).await
}

pub(super) async fn cancel_delete_tenant(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    apply_lifecycle(user, id, LifecycleAction::CancelDelete, catalog, audit).await
}

fn validate_shape(tenant: &TenantRecord) -> Result<(), WebError> {
    if tenant.name.trim().is_empty() {
        return Err(WebError::BadRequest("tenant.name.required".into()));
    }
    if tenant.name.chars().count() > 128 {
        return Err(WebError::BadRequest("tenant.name.too_long".into()));
    }
    if tenant
        .description
        .as_deref()
        .is_some_and(|value| value.chars().count() > 500)
    {
        return Err(WebError::BadRequest("tenant.description.too_long".into()));
    }
    Ok(())
}

/// Normalize and validate a tenant's product assignments.
///
/// Unknown product ids fail closed; duplicates are dropped. `single` mode
/// rejects any assignment (`product_mode_single`); `multi` mode requires at
/// least one when `require` is true.
fn normalize_product_ids(
    ids: Vec<String>,
    scope: &TenantScope,
    products: &crate::product_catalog::ProductCatalog,
    require: bool,
) -> Result<Vec<String>, WebError> {
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        if products.get(id).is_none() {
            return Err(WebError::BadRequest("product_invalid".into()));
        }
        if !out.iter().any(|existing| existing == id) {
            out.push(id.to_string());
        }
    }
    out.sort();
    match scope {
        TenantScope::Single => {
            if !out.is_empty() {
                return Err(WebError::BadRequest("product_mode_single".into()));
            }
        }
        TenantScope::Multi => {
            if require && out.is_empty() {
                return Err(WebError::BadRequest("product_required".into()));
            }
        }
    }
    Ok(out)
}

/// Trim, drop blanks and collapse duplicates of an administrator id list.
///
/// First occurrence wins, so the operator's order decides which administrator is
/// the provisioning bootstrap.
fn normalize_admin_user_ids(ids: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        if !out.iter().any(|existing| existing == id) {
            out.push(id.to_string());
        }
    }
    out
}

/// Validate every named administrator before anything is written.
///
/// A tenant administrator is a tenant-domain ordinary account: a platform
/// operator (`is_super_admin`) holds no membership (ADR-031), so naming one is
/// refused rather than silently written as a tenant member.
async fn resolve_admin_accounts(users: &dyn UserDirectory, ids: &[String]) -> Result<(), WebError> {
    for id in ids {
        let Some(account) = users.find_by_id(id).await.map_err(WebError::from)? else {
            return Err(WebError::NotFound);
        };
        if crate::tenant::is_super_admin(&account) {
            return Err(WebError::BadRequest(
                "platform_admin_membership_exclusive".into(),
            ));
        }
    }
    Ok(())
}

/// Administrator role id of a tenant: the built-in Owner role.
fn tenant_owner_role_ids(tenant_id: &str) -> Vec<String> {
    vec![crate::owner::owner_role_id(tenant_id)]
}

/// The products an administrator decision spans: the assignment before the
/// request plus the one it leaves behind.
///
/// Detection has to span both sides. A product swap (`{commerce}` →
/// `{content}`) would otherwise stop counting the administrator who only holds
/// the lost product's system role the moment the assignment is written — such a
/// tenant would end the edit with no administrator at all, and a removal could
/// not revoke the one the operator just dropped.
fn span_products(before: &[String], after: &[String]) -> Vec<String> {
    let mut out: Vec<String> = before.iter().chain(after.iter()).cloned().collect();
    out.sort();
    out.dedup();
    out
}

/// Stores and side-effect ports the administrator grant path writes through.
///
/// One bundle instead of eight positional arguments: create and update wire the
/// same inputs, and a new port lands in one place.
struct AdminGrantContext<'a> {
    catalog: &'a dyn CatalogStore,
    users: &'a dyn UserDirectory,
    inv: &'a dyn SessionInvalidation,
}

impl AdminGrantContext<'_> {
    /// Make every named account a tenant administrator of `tenant_id`.
    ///
    /// An administrator is an ordinary tenant account: a tenant membership
    /// (created on the tenant root department when the account had none, active)
    /// holding the tenant system role of **every** product the tenant owns. The
    /// role is what binds the product; nothing else is written.
    ///
    /// Add-only: an existing membership keeps its operator-set status and its
    /// business roles and only gains the derived ones; naming a member again is
    /// never an un-disable. Re-running an unchanged set writes nothing new. Each
    /// touched account has its authorization re-materialized and its sessions
    /// revoked, so a new role never waits for the next login. This is the
    /// addition half of [`reconcile_tenant_admins`]; the removal half is
    /// [`revoke_tenant_admin`], and both end in [`rematerialize`].
    ///
    /// `product_ids` is the assignment the tenant owns **now**: a target is
    /// never granted the system role of a product the tenant is losing.
    async fn apply(
        &self,
        tenant_id: &str,
        _product_ids: &[String],
        admin_user_ids: &[String],
    ) -> Result<(), String> {
        if admin_user_ids.is_empty() {
            return Ok(());
        }
        let catalog = self.catalog;
        crate::owner::ensure_owner_role(catalog, tenant_id).await?;
        let system_role_ids = tenant_owner_role_ids(tenant_id);
        for user_id in admin_user_ids {
            let mut membership = match catalog
                .get_membership(user_id.clone(), tenant_id.to_string())
                .await?
            {
                Some(existing) => existing,
                None => crate::catalog::active_membership_at(
                    user_id,
                    tenant_id,
                    Vec::new(),
                    Some(provisioned_root_dept_id(tenant_id)),
                    (now_unix() * 1000) as i64,
                ),
            };
            for role_id in &system_role_ids {
                if !membership.role_ids.iter().any(|id| id == role_id) {
                    membership.role_ids.push(role_id.clone());
                }
            }
            membership.role_ids.sort();
            rematerialize(self, &membership).await?;
        }
        Ok(())
    }
}

/// Persist one membership, re-materialize the authority it resolves to and drop
/// the account's sessions.
///
/// The one tail both halves of the administrator reconciliation share: a grant
/// and a revocation differ only in the role list they write, never in how the
/// result lands on the account.
async fn rematerialize(
    ctx: &AdminGrantContext<'_>,
    membership: &crate::catalog::UserTenantMembership,
) -> Result<(), String> {
    let user_id = membership.user_id.as_str();
    ctx.catalog.save_membership(membership.clone()).await?;
    crate::authz_sync::refresh_membership(ctx.catalog, membership).await?;
    crate::authz_sync::refresh_account_authz(ctx.catalog, ctx.users, ctx.inv, user_id).await?;
    ctx.inv.revoke_user_sessions(user_id).await?;
    Ok(())
}

/// The administrators among an already-read membership page: the members holding
/// the tenant system role of any of `product_ids`, sorted by user id.
///
/// The one predicate every reader shares — the list projection, the
/// product-change extension and the reconciliation — so a row can never report a
/// different administrator set than the one the writes enforce. Membership status
/// is not a filter: a disabled membership still carries the role ids, so it still
/// counts. The predicate proves *a holder exists*, not that a usable administrator
/// exists; restoring one is a member-management action.
fn admin_ids_among(
    memberships: &[crate::catalog::UserTenantMembership],
    tenant_id: &str,
    _product_ids: &[String],
) -> BTreeSet<String> {
    let system_role_ids: BTreeSet<String> =
        tenant_owner_role_ids(tenant_id).into_iter().collect();
    memberships
        .iter()
        .filter(|membership| {
            membership
                .role_ids
                .iter()
                .any(|role_id| system_role_ids.contains(role_id))
        })
        .map(|membership| membership.user_id.clone())
        .collect()
}

/// User ids of the administrators of `tenant_id` **for `product_ids`**, read
/// straight from the catalog (the product-only edit path).
async fn current_tenant_admin_ids(
    catalog: &dyn CatalogStore,
    tenant_id: &str,
    product_ids: &[String],
) -> Result<BTreeSet<String>, String> {
    let memberships = catalog
        .list_memberships_for_tenant(tenant_id.to_string())
        .await?;
    Ok(admin_ids_among(&memberships, tenant_id, product_ids))
}

/// Take administrator authority away from one member of `tenant_id`.
///
/// Every role of `system_role_ids` — the tenant system roles of the products the
/// request spans — is stripped from the membership; the business roles and the
/// membership row itself stay, so the account keeps working in the tenant with
/// the authority the operator granted by hand. The stripped membership is
/// re-materialized through [`rematerialize`], so no validated session survives
/// with the removed authority. Returns whether anything was stripped: a member
/// without a spanned system role (or without a membership) is left untouched and
/// must not be audited as a removal.
async fn revoke_tenant_admin(
    ctx: &AdminGrantContext<'_>,
    tenant_id: &str,
    user_id: &str,
    system_role_ids: &BTreeSet<String>,
) -> Result<bool, String> {
    let Some(mut membership) = ctx
        .catalog
        .get_membership(user_id.to_string(), tenant_id.to_string())
        .await?
    else {
        return Ok(false);
    };
    let before = membership.role_ids.len();
    membership
        .role_ids
        .retain(|role_id| !system_role_ids.contains(role_id));
    if membership.role_ids.len() == before {
        return Ok(false);
    }
    rematerialize(ctx, &membership).await?;
    Ok(true)
}

/// Reconcile the administrators of `tenant_id` to `target`.
///
/// The target set is enforced in both directions, and the two directions read
/// different product sets on purpose:
/// - a member who administers the tenant under `detect_products` — the old
///   **or** the new assignment — and is outside `target` loses the tenant system
///   roles of that span ([`revoke_tenant_admin`]): an administrator holding only
///   the role of a product the tenant is losing is still revoked;
/// - a target that does not yet hold a system role of the new assignment
///   (`owned_products`) is granted through [`AdminGrantContext::apply`] — the
///   same add-only path tenant create uses — and audited as `tenant_admin.add`
///   only when it was no administrator before at all: a product change extending
///   an existing administrator is not a new grant.
///
/// One membership read decides both directions, and both sides derive their
/// holders through [`admin_ids_among`] — the very predicate the list projection
/// uses — so the write target and the reported row can never disagree. Each loss
/// and each gain is audited on its own (`tenant_admin.remove` /
/// `tenant_admin.add`, payload `user_id`), because the tenant-level `update`
/// entry only records the tenant row. A target that already matches both sets
/// writes nothing. `target` must be non-empty; the last-administrator guard
/// itself sits in the caller, before any write.
async fn reconcile_tenant_admins(
    ctx: &AdminGrantContext<'_>,
    tenant_id: &str,
    detect_products: &[String],
    owned_products: &[String],
    target: &[String],
    audit: &dyn AuditSink,
    actor_user_id: &str,
) -> Result<(), WebError> {
    let detect_roles: BTreeSet<String> =
        tenant_owner_role_ids(tenant_id).into_iter().collect();
    let target_set: BTreeSet<&str> = target.iter().map(String::as_str).collect();
    let memberships = ctx
        .catalog
        .list_memberships_for_tenant(tenant_id.to_string())
        .await
        .map_err(WebError::Internal)?;
    let current = admin_ids_among(&memberships, tenant_id, detect_products);
    let on_owned_assignment = admin_ids_among(&memberships, tenant_id, owned_products);
    for user_id in current
        .iter()
        .filter(|user_id| !target_set.contains(user_id.as_str()))
    {
        let stripped = revoke_tenant_admin(ctx, tenant_id, user_id, &detect_roles)
            .await
            .map_err(WebError::Internal)?;
        if !stripped {
            continue;
        }
        append_audit(
            audit,
            Some(actor_user_id),
            "system.tenants",
            Some(tenant_id),
            "tenant_admin.remove",
            Some(json!({ "user_id": user_id })),
            None,
        )
        .await?;
    }
    for user_id in target
        .iter()
        .filter(|user_id| !on_owned_assignment.contains(*user_id))
    {
        ctx.apply(tenant_id, owned_products, std::slice::from_ref(user_id))
            .await
            .map_err(WebError::Internal)?;
        if current.contains(user_id) {
            continue;
        }
        append_audit(
            audit,
            Some(actor_user_id),
            "system.tenants",
            Some(tenant_id),
            "tenant_admin.add",
            None,
            Some(json!({ "user_id": user_id })),
        )
        .await?;
    }
    Ok(())
}

/// Delete the tenant roles the assignment no longer owns, strip and revoke their
/// holders, and audit one removal per product that actually lost roles.
///
/// The delete set is derived from **state**, not from the request's before/after
/// diff: every tenant role whose `product_id` is set and is not in
/// `owned_products` goes. That makes the cascade retryable — a failed edit whose
/// product write and role deletes stopped halfway leaves unowned roles behind,
/// and the retried request, whose diff is now empty, still finds and removes them
/// — and idempotent: a second run deletes nothing, audits nothing and revokes
/// nobody.
///
/// Any tenant role grant outside the new ceiling is stripped (relative
/// difference: capabilities still provided by another assigned product or the
/// base surface survive). Owner roles are runtime-computed and never rewritten.
///
/// In this order:
/// 1. memberships holding an unowned role are collected from the snapshot read
///    before the first strip (the strip rewrites the very rows a later read would
///    see, and a swapped or removed administrator would vanish from it);
/// 2. each role is stripped through [`crate::authz_sync::delete_role_with_holders`]
///    — assignments and materialized authority first — and only then deleted;
/// 3. each product that lost at least one role is audited once as
///    `tenant.product.remove` (resource `system.tenants`, target the tenant,
///    payload `product_id`);
/// 4. each affected account is revoked once: a membership may hold roles of
///    several removed products, and the account-level refresh only revokes when
///    the materialized authority actually changed.
async fn cascade_unassigned_products(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    tenant_id: &str,
    before_products: &[String],
    owned_products: &[String],
    products: &crate::product_catalog::ProductCatalog,
    audit: &dyn AuditSink,
    actor_user_id: &str,
) -> Result<(), WebError> {
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    let allowed = crate::tenant_rbac::tenant_role_ceiling(owned_products, products, &menus);
    crate::authz_sync::strip_tenant_grants_to_ceiling(
        catalog, users, inv, tenant_id, &allowed,
    )
    .await
    .map_err(WebError::Internal)?;
    for product_id in before_products {
        if owned_products.iter().any(|id| id == product_id) {
            continue;
        }
        append_audit(
            audit,
            Some(actor_user_id),
            "system.tenants",
            Some(tenant_id),
            "tenant.product.remove",
            None,
            Some(json!({ "product_id": product_id })),
        )
        .await?;
    }
    Ok(())
}

fn now_unix() -> u64 {
    forge_auth::unix_now()
}

pub(super) async fn list_tenants(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.access")?;
    require_platform_console(&user)?;
    let keyword = params
        .get("q")
        .map(|value| value.trim().to_lowercase())
        .filter(|value| !value.is_empty());
    let mut tenants = catalog.list_tenants().await.map_err(WebError::Internal)?;
    if let Some(keyword) = keyword.as_deref() {
        tenants.retain(|tenant| {
            tenant.name.to_lowercase().contains(keyword)
                || tenant.id.contains(keyword)
                || tenant
                    .description
                    .as_deref()
                    .is_some_and(|value| value.to_lowercase().contains(keyword))
        });
    }
    let mut tenant_products: HashMap<String, Vec<String>> = HashMap::new();
    for (tenant_id, product_id) in catalog
        .list_all_tenant_products()
        .await
        .map_err(WebError::Internal)?
    {
        tenant_products.entry(tenant_id).or_default().push(product_id);
    }
    // One membership read per tenant answers both row questions — how many
    // members it has and who administers it — and the administrator predicate is
    // the very one the update guard enforces (`admin_ids_among`).
    let mut user_counts: HashMap<String, u64> = HashMap::new();
    let mut tenant_admins: HashMap<String, Vec<String>> = HashMap::new();
    for tenant in &tenants {
        let memberships = catalog
            .list_memberships_for_tenant(tenant.id.clone())
            .await
            .map_err(WebError::Internal)?;
        if !memberships.is_empty() {
            user_counts.insert(tenant.id.clone(), memberships.len() as u64);
        }
        let admins: Vec<String> = admin_ids_among(
            &memberships,
            &tenant.id,
            tenant_products
                .get(&tenant.id)
                .map(Vec::as_slice)
                .unwrap_or_default(),
        )
        .into_iter()
        .collect();
        tenant_admins.insert(tenant.id.clone(), admins);
    }
    // Usernames resolve through one users-directory read and only when some row
    // actually has an administrator. An id the directory does not know keeps the
    // id, so the operator still sees the account that holds the authority.
    let mut usernames: HashMap<String, String> = HashMap::new();
    if tenant_admins.values().any(|admins| !admins.is_empty()) {
        for account in users.list().await.map_err(WebError::from)? {
            usernames.insert(account.id, account.username);
        }
    }
    let mut dept_counts: HashMap<String, u64> = HashMap::new();
    for dept in catalog.list_depts().await.map_err(WebError::Internal)? {
        if let Some(tenant) = dept.tenant_id {
            *dept_counts.entry(tenant).or_default() += 1;
        }
    }
    let data: Vec<Value> = tenants
        .into_iter()
        .map(|tenant| {
            let users = user_counts.get(&tenant.id).copied().unwrap_or(0);
            let depts = dept_counts.get(&tenant.id).copied().unwrap_or(0);
            let product_ids = tenant_products.get(&tenant.id).cloned().unwrap_or_default();
            let admin_user_ids: Vec<String> =
                tenant_admins.get(&tenant.id).cloned().unwrap_or_default();
            let admin_usernames: Vec<String> = admin_user_ids
                .iter()
                .map(|id| usernames.get(id).cloned().unwrap_or_else(|| id.clone()))
                .collect();
            json!({
                "id": tenant.id,
                "name": tenant.name,
                "status": tenant.status.as_str(),
                "description": tenant.description,
                "product_ids": product_ids,
                "admin_user_ids": admin_user_ids,
                "admin_usernames": admin_usernames,
                "created_at": tenant.created_at,
                "updated_at": tenant.updated_at,
                "user_count": users,
                "dept_count": depts,
            })
        })
        .collect();
    let total = data.len() as u64;
    let page = forge_admin_runtime::parse_page_request(&params, 20, 100)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    let start = page.offset() as usize;
    let data: Vec<Value> = data
        .into_iter()
        .skip(start)
        .take(page.page_size as usize)
        .collect();
    Ok(Json(
        json!({ "data": data, "total": total, "page": page.page, "pageSize": page.page_size }),
    ))
}

/// Create body: tenant + first Owner + optional deployment attachments.
#[derive(Deserialize)]
pub(super) struct CreateTenantBody {
    #[serde(flatten)]
    tenant: TenantRecord,
    #[serde(default)]
    product_ids: Vec<String>,
    #[serde(default)]
    owner_email: String,
    #[serde(default)]
    owner_name: Option<String>,
    #[serde(default)]
    initial_password: Option<String>,
    #[serde(default)]
    attachment_file_ids: Vec<String>,
}

fn normalize_email(raw: &str) -> String {
    raw.trim().to_lowercase()
}

async fn resolve_username(
    users: &dyn UserDirectory,
    email: &str,
    requested: Option<&str>,
) -> Result<String, WebError> {
    let base = requested
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            email
                .split('@')
                .next()
                .unwrap_or("owner")
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect()
        });
    let base = if base.is_empty() { "owner".to_string() } else { base };
    if users
        .find_by_username(&base)
        .await
        .map_err(WebError::from)?
        .is_none()
    {
        return Ok(base);
    }
    for n in 2..1000 {
        let candidate = format!("{base}{n}");
        if users
            .find_by_username(&candidate)
            .await
            .map_err(WebError::from)?
            .is_none()
        {
            return Ok(candidate);
        }
    }
    Err(WebError::Conflict("username already exists".into()))
}

async fn resolve_owner_account(
    users: &dyn UserDirectory,
    catalog: &dyn CatalogStore,
    hasher: &dyn PasswordHasher,
    email: &str,
    owner_name: Option<&str>,
    initial_password: Option<&str>,
) -> Result<(UserAccount, bool), WebError> {
    if let Some(account) = users.find_by_email(email).await.map_err(WebError::from)? {
        if account.deleted || account.status != UserStatus::Active {
            return Err(WebError::BadRequest("owner_account_inactive".into()));
        }
        if account.is_super_admin {
            return Err(WebError::BadRequest("owner_is_platform_admin".into()));
        }
        let memberships = catalog
            .list_memberships_for_user(account.id.clone())
            .await
            .map_err(WebError::Internal)?;
        if memberships.iter().any(|m| m.tenant_id.is_none()) {
            return Err(WebError::BadRequest("owner_is_platform_admin".into()));
        }
        return Ok((account, false));
    }
    let username = resolve_username(users, email, owner_name).await?;
    let seed_password = match initial_password {
        Some(raw) if !raw.trim().is_empty() => raw.to_string(),
        _ => format!("pending-{}", Uuid::new_v4()),
    };
    let password = hasher.hash(&seed_password).map_err(WebError::from)?;
    let mut attrs = forge_kernel::core::AttrMap::new();
    attrs.insert("email", email);
    attrs.insert("must_change_password", "true");
    if initial_password.map(str::trim).filter(|v| !v.is_empty()).is_none() {
        attrs.insert("pending_activation", "true");
    }
    let account = UserAccount {
        id: Uuid::new_v4().to_string(),
        username,
        password,
        status: UserStatus::Active,
        permissions: Vec::new(),
        perm_version: 1,
        deleted: false,
        attrs,
        allowed_entries: vec!["admin".into()],
        locale: "zh-CN".into(),
        is_super_admin: false,
    };
    Ok((account, true))
}

pub(super) async fn create_tenant(
    user: CurrentUser,
    State(users): State<SharedUsers>,
    State(hasher): State<SharedHasher>,
    State(catalog): State<SharedCatalog>,
    State(_apps): State<crate::app_catalog::SharedAppCatalog>,
    State(products): State<SharedProductRegistry>,
    State(scope): State<SharedTenantScope>,
    State(inv): State<SharedInvalidation>,
    State(audit): State<SharedAudit>,
    State(invites): State<SharedPlatformInviteLedger>,
    State(attachments): State<super::SharedTenantAttachments>,
    Json(body): Json<CreateTenantBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.create")?;
    require_platform_console(&user)?;
    if *scope == TenantScope::Single {
        return Err(WebError::BadRequest("tenant_mode_single".into()));
    }
    let CreateTenantBody {
        mut tenant,
        product_ids,
        owner_email,
        owner_name,
        initial_password,
        attachment_file_ids,
    } = body;
    let email = normalize_email(&owner_email);
    if email.is_empty() || !email.contains('@') {
        return Err(WebError::BadRequest("invalid_email".into()));
    }
    tenant.name = tenant.name.trim().to_string();
    tenant.description = tenant.description.map(|value| value.trim().to_string());
    validate_shape(&tenant)?;
    let product_ids = normalize_product_ids(
        product_ids,
        scope.as_ref(),
        products.snapshot().as_ref(),
        true,
    )?;
    attachments
        .validate(&user, &attachment_file_ids)
        .await
        .map_err(WebError::BadRequest)?;
    if tenant.id.trim().is_empty() {
        for _ in 0..5 {
            let candidate = format!("t-{}", &Uuid::new_v4().simple().to_string()[..10]);
            if catalog
                .get_tenant(candidate.clone())
                .await
                .map_err(WebError::Internal)?
                .is_none()
            {
                tenant.id = candidate;
                break;
            }
        }
        if tenant.id.trim().is_empty() {
            return Err(WebError::Internal("tenant id generation failed".into()));
        }
    } else {
        tenant.id = validate_tenant_id(&tenant.id)
            .map_err(|_| WebError::BadRequest("tenant_invalid".into()))?;
    }
    if catalog
        .get_tenant(tenant.id.clone())
        .await
        .map_err(WebError::Internal)?
        .is_some()
    {
        return Err(WebError::Conflict("tenant already exists".into()));
    }
    let (owner, owner_created) = resolve_owner_account(
        users.as_ref(),
        catalog.as_ref(),
        hasher.as_ref(),
        &email,
        owner_name.as_deref(),
        initial_password.as_deref(),
    )
    .await?;
    let now = now_unix();
    tenant.created_at = now;
    tenant.updated_at = now;
    let provisioned = provision_new_tenant(
        catalog.as_ref(),
        tenant,
        product_ids.clone(),
        Some(owner.id.clone()),
    )
    .await
    .map_err(WebError::Internal)?;
    if owner_created {
        users
            .save(owner.clone())
            .await
            .map_err(WebError::from)?;
    }
    let grant_result = async {
        crate::owner::ensure_owner_role(catalog.as_ref(), &provisioned.tenant.id)
            .await?;
        AdminGrantContext {
            catalog: catalog.as_ref(),
            users: users.as_ref(),
            inv: inv.as_ref(),
        }
        .apply(
            &provisioned.tenant.id,
            &product_ids,
            std::slice::from_ref(&owner.id),
        )
        .await
    }
    .await;
    if let Err(error) = grant_result {
        let _ = catalog
            .delete_tenant(provisioned.tenant.id.clone())
            .await;
        if owner_created {
            let mut orphan = owner.clone();
            orphan.deleted = true;
            orphan.status = UserStatus::Disabled;
            orphan.perm_version = orphan.perm_version.saturating_add(1);
            let _ = users.save(orphan).await;
        }
        return Err(WebError::Internal(error));
    }
    let tenant = provisioned.tenant;
    let issued = invites
        .enqueue_activation(
            &email,
            &owner.id,
            Some(now.saturating_add(7 * 24 * 60 * 60)),
        )
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.tenants",
        Some(&tenant.id),
        "create",
        None,
        Some(json!({
            "tenant": tenant,
            "owner_email": email,
            "attachment_file_ids": attachment_file_ids,
            "invitation_id": issued.token.id,
        })),
    )
    .await?;
    Ok(Json(json!({
        "data": tenant,
        "invitation_id": issued.token.id,
    })))
}

#[derive(Deserialize)]
pub(super) struct UpdateTenantBody {
    #[serde(flatten)]
    tenant: TenantRecord,
    /// `None` leaves the current product assignments untouched.
    #[serde(default)]
    product_ids: Option<Vec<String>>,
    /// `None` leaves the current administrators untouched.
    #[serde(default)]
    admin_user_ids: Option<Vec<String>>,
}

pub(super) async fn update_tenant(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(products): State<SharedProductRegistry>,
    State(_apps): State<SharedAppCatalog>,
    State(scope): State<SharedTenantScope>,
    State(inv): State<SharedInvalidation>,
    State(shell_resolver): State<crate::SharedShellResolver>,
    State(audit): State<SharedAudit>,
    Json(body): Json<UpdateTenantBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.update")?;
    require_platform_console(&user)?;
    let UpdateTenantBody {
        mut tenant,
        product_ids,
        admin_user_ids,
    } = body;
    let admin_user_ids = admin_user_ids.map(normalize_admin_user_ids);
    // Single mode derives the reserved tenant's assignment from the catalog (boot
    // bootstrap and product create/delete), never from operator input; the
    // console still posts an empty list on every edit. Accepting it would unassign
    // the tenant and strip the system roles the deployment derives, so the body
    // list is dropped there instead of written.
    let product_ids = product_ids.filter(|_| scope.as_ref().is_multi());
    let id =
        validate_tenant_id(id.trim()).map_err(|_| WebError::BadRequest("tenant_invalid".into()))?;
    let before = catalog
        .get_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    // Administrators are validated only once the tenant is known: an unknown
    // tenant is `NotFound` regardless of who the body names.
    if let Some(ids) = admin_user_ids.as_deref() {
        resolve_admin_accounts(users.as_ref(), ids).await?;
        // Last-administrator guard: an explicit empty set would leave the tenant
        // with nobody able to administer it. Refused before anything is written.
        // It proves *a holder exists*, not that a usable active administrator
        // exists: membership status is deliberately not a filter (a disabled
        // membership still carries the role ids), so restoring usability stays a
        // member-management action.
        if ids.is_empty() {
            return Err(WebError::BadRequest("tenant_admin_required".into()));
        }
    }
    tenant.id = id;
    tenant.name = tenant.name.trim().to_string();
    tenant.description = tenant.description.map(|value| value.trim().to_string());
    validate_shape(&tenant)?;
    let new_products = match product_ids {
        Some(ids) => Some(normalize_product_ids(
            ids,
            scope.as_ref(),
            products.snapshot().as_ref(),
            true,
        )?),
        None => None,
    };
    if tenant.status == TenantStatus::Disabled && tenant.id == SINGLE_TENANT_ID {
        return Err(WebError::BadRequest("tenant.default_immutable".into()));
    }
    tenant.created_at = before.created_at;
    tenant.updated_at = now_unix();
    // The assignments on both sides of the write, each read at most once and only
    // by an edit that needs it: `owned_products` is what administrators are
    // granted, `before_products` the assignment they are losing — either one only
    // when the assignment or the administrator list changes. A plain rename reads
    // neither and snapshots no catalog.
    let (product_edit, before_products, owned_products) = match new_products {
        Some(product_ids) => {
            let before_products = catalog
                .list_tenant_products(tenant.id.clone())
                .await
                .map_err(WebError::Internal)?;
            let products_changed = before_products != product_ids;
            products.ensure_fresh(std::time::Duration::from_secs(5)).await.map_err(WebError::Internal)?;
            let product_catalog = products.snapshot();
            // Tenant row + product assignments commit together.
            catalog
                .update_tenant_with_products(tenant.clone(), product_ids.clone())
                .await
                .map_err(WebError::Internal)?;
            let _ = product_catalog;
            if products_changed {
                let sync = crate::EntitlementSync {
                    catalog: catalog.as_ref(),
                    users: users.as_ref(),
                    inv: inv.as_ref(),
                    shell_resolver: shell_resolver.as_ref(),
                };
                sync.revoke_members(&tenant.id)
                    .await
                    .map_err(WebError::Internal)?;
            }
            (true, before_products, product_ids)
        }
        None => {
            catalog
                .save_tenant(tenant.clone())
                .await
                .map_err(WebError::Internal)?;
            let owned = if admin_user_ids.is_some() {
                catalog
                    .list_tenant_products(tenant.id.clone())
                    .await
                    .map_err(WebError::Internal)?
            } else {
                Vec::new()
            };
            (false, Vec::new(), owned)
        }
    };
    // Administrators are reconciled only after the product writes: the tenant
    // system roles the target accounts need already exist (`sync_tenant_system_roles`
    // ran above for this very assignment) and the tenant's assignments are final.
    if product_edit || admin_user_ids.is_some() {
        // Detection spans the old and the new assignment so a swap still counts
        // — and can still revoke — the sole administrator who only holds the lost
        // product's system role. Roles land on the new assignment.
        let detect_products = span_products(&before_products, &owned_products);
        let ctx = AdminGrantContext {
            catalog: catalog.as_ref(),
            users: users.as_ref(),
            inv: inv.as_ref(),
        };
        match admin_user_ids.as_deref() {
            // An explicit list is the full administrator set: a member who
            // administers the tenant under either assignment and is outside it
            // loses this tenant's system roles, a target gains the new
            // assignment's.
            Some(target) => {
                reconcile_tenant_admins(
                    &ctx,
                    &tenant.id,
                    &detect_products,
                    &owned_products,
                    target,
                    &*audit,
                    &user.user.id,
                )
                .await?;
            }
            // A product change also reaches the administrators it counts: each
            // gains the system role of every product the tenant owns now. The
            // role of a product the tenant lost is withdrawn by the unassignment
            // cascade, not here.
            None => {
                let admins: Vec<String> =
                    current_tenant_admin_ids(catalog.as_ref(), &tenant.id, &detect_products)
                        .await
                        .map_err(WebError::Internal)?
                        .into_iter()
                        .collect();
                ctx.apply(&tenant.id, &owned_products, &admins)
                    .await
                    .map_err(WebError::Internal)?;
            }
        }
    }
    // The unassignment cascade runs **after** the administrator reconciliation,
    // deliberately: detection spans the lost and the owned assignment by role id,
    // so stripping the lost product's roles first would erase the holder a swap
    // still has to extend (or revoke) and the edit would count nobody holding the
    // product it is losing. The new products' roles exist by then too
    // (`sync_tenant_system_roles` ran in the product write), so no membership is
    // ever stripped before the assignment that replaces its role is in place.
    // The cascade derives its delete set from the tenant's roles against the
    // assignment it now owns, so a retried edit removes what a failed run left
    // behind even when its own diff is already empty.
    if product_edit {
        cascade_unassigned_products(
            catalog.as_ref(),
            users.as_ref(),
            inv.as_ref(),
            &tenant.id,
            &before_products,
            &owned_products,
            products.snapshot().as_ref(),
            &*audit,
            &user.user.id,
        )
        .await?;
    }
    if before.status != TenantStatus::Disabled && tenant.status == TenantStatus::Disabled {
        let members = catalog
            .list_memberships_for_tenant(tenant.id.clone())
            .await
            .map_err(WebError::Internal)?;
        for membership in members {
            if let Some(account) = users
                .find_by_id(&membership.user_id)
                .await
                .map_err(WebError::from)?
            {
                if !crate::tenant::is_super_admin(&account) {
                    let _ = inv.revoke_user_sessions(&account.id).await;
                }
            }
        }
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.tenants",
        Some(&tenant.id),
        "update",
        serde_json::to_value(&before).ok(),
        serde_json::to_value(&tenant).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": tenant })))
}

pub(super) async fn delete_tenant(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(_users): State<SharedUsers>,
    State(shell_resolver): State<crate::SharedShellResolver>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.delete")?;
    require_platform_console(&user)?;
    let id =
        validate_tenant_id(id.trim()).map_err(|_| WebError::BadRequest("tenant_invalid".into()))?;
    if id == SINGLE_TENANT_ID {
        return Err(WebError::BadRequest("tenant.default_immutable".into()));
    }
    let before = catalog
        .get_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if !catalog
        .list_memberships_for_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?
        .is_empty()
    {
        return Err(WebError::Conflict("tenant has users".into()));
    }
    // The provisioned root department (and the cloned role set) belong to the
    // tenant itself, so they never block deletion — a tenant is created with
    // them. Any other department is business data.
    let root_dept_id = crate::tenant_provision::provisioned_root_dept_id(&id);
    if catalog
        .list_depts()
        .await
        .map_err(WebError::Internal)?
        .iter()
        .any(|dept| dept.tenant_id.as_deref() == Some(id.as_str()) && dept.id != root_dept_id)
    {
        return Err(WebError::Conflict("tenant has departments".into()));
    }
    for role in catalog
        .list_roles(id.clone())
        .await
        .map_err(WebError::Internal)?
    {
        catalog
            .delete_role(id.clone(), role.id)
            .await
            .map_err(WebError::Internal)?;
    }
    if catalog
        .get_dept(root_dept_id.clone())
        .await
        .map_err(WebError::Internal)?
        .is_some()
    {
        catalog
            .delete_dept(root_dept_id)
            .await
            .map_err(WebError::Internal)?;
    }
    catalog
        .delete_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?;
    shell_resolver.invalidate_tenant(&id);
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.tenants",
        Some(&id),
        "delete",
        serde_json::to_value(&before).ok(),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}
