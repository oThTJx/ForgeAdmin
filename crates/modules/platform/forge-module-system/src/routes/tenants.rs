//! Tenant registry: platform-operator CRUD for deployment tenants.
#![cfg_attr(not(feature = "platform-console"), allow(dead_code))]

use super::{require_perm, SharedCatalog, SharedInvalidation, SharedUsers};
use crate::app_catalog::SharedAppCatalog;
use crate::catalog::{CatalogStore, TenantRecord, TenantStatus};
use crate::product_catalog::SharedProductRegistry;
use crate::tenant::{SharedTenantScope, TenantScope};
use crate::tenant_provision::{provision_new_tenant, provisioned_root_dept_id};
use axum::extract::{Path, Query, State};
use axum::Json;
use forge_admin_runtime::{append_audit, AuditSink, SharedAudit};
use forge_auth::{CurrentUser, UserDirectory};
use forge_kernel::core::{validate_tenant_id, SessionInvalidation, SINGLE_TENANT_ID};
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(super) fn require_platform_console(user: &CurrentUser) -> Result<(), WebError> {
    crate::tenant::require_platform_domain(user)
}

/// Built-in product every tenant receives so account management always exists.
pub(super) const TENANT_ADMIN_PRODUCT: &str = "tenant.admin";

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

/// Tenant-domain system role id of every assigned product, sorted and unique.
fn tenant_system_role_ids(tenant_id: &str, product_ids: &[String]) -> Vec<String> {
    let mut out: Vec<String> = product_ids
        .iter()
        .map(|product_id| crate::role_product::tenant_system_role_id(tenant_id, product_id))
        .collect();
    out.sort();
    out.dedup();
    out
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
        product_ids: &[String],
        admin_user_ids: &[String],
    ) -> Result<(), String> {
        if admin_user_ids.is_empty() {
            return Ok(());
        }
        let catalog = self.catalog;
        let system_role_ids = tenant_system_role_ids(tenant_id, product_ids);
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
    product_ids: &[String],
) -> BTreeSet<String> {
    let system_role_ids: BTreeSet<String> =
        tenant_system_role_ids(tenant_id, product_ids).into_iter().collect();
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
        tenant_system_role_ids(tenant_id, detect_products).into_iter().collect();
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
/// Both the product's tenant system role (`{tenant}:sys:{product}`) and its
/// operator-authored **business** roles (`product_id` set, `system` false) are
/// derivations of the assignment: once the tenant is unassigned, they carry a
/// ceiling nobody authorized any more. The system role would be re-derived from
/// nothing, the business role would linger as a licence the tenant does not own,
/// so both rows go — the same rule product delete applies to its system roles.
/// A role without `product_id` (hand-written business roles) belongs to no
/// product and is never touched.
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
    owned_products: &[String],
    audit: &dyn AuditSink,
    actor_user_id: &str,
) -> Result<(), WebError> {
    let unowned: Vec<(String, String)> = catalog
        .list_roles(tenant_id.to_string())
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .filter_map(|role| {
            let product_id = role.product_id?;
            if owned_products.iter().any(|kept| kept == &product_id) {
                return None;
            }
            Some((product_id, role.id))
        })
        .collect();
    if unowned.is_empty() {
        return Ok(());
    }
    // Read once, before the first strip: the cascade rewrites these rows.
    let memberships = catalog
        .list_memberships_for_tenant(tenant_id.to_string())
        .await
        .map_err(WebError::Internal)?;
    let mut affected: BTreeSet<String> = BTreeSet::new();
    let mut stripped_products: BTreeSet<String> = BTreeSet::new();
    for (product_id, role_id) in unowned {
        for membership in &memberships {
            if membership.role_ids.iter().any(|held| held == &role_id) {
                affected.insert(membership.user_id.clone());
            }
        }
        crate::authz_sync::delete_role_with_holders(catalog, users, inv, tenant_id, &role_id)
            .await
            .map_err(WebError::Internal)?;
        stripped_products.insert(product_id);
    }
    for product_id in &stripped_products {
        append_audit(
            audit,
            Some(actor_user_id),
            "system.tenants",
            Some(tenant_id),
            "tenant.product.remove",
            Some(json!({ "product_id": product_id })),
            None,
        )
        .await?;
    }
    for user_id in &affected {
        let _ = inv.revoke_user_sessions(user_id).await;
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

/// Create body: the tenant row plus its first administrators.
///
/// Platform operators hold no membership (ADR-031), so a new tenant's
/// administrators are named explicitly and each receives a tenant membership.
/// The list is **required** (an empty one is `tenant_admin_required` in both
/// scope modes): without an administrator nobody could administer the tenant.
/// Their authority is the product-derived tenant system role of every assigned
/// product, not a cloned blueprint.
#[derive(Deserialize)]
pub(super) struct CreateTenantBody {
    #[serde(flatten)]
    tenant: TenantRecord,
    #[serde(default)]
    product_ids: Vec<String>,
    #[serde(default)]
    admin_user_ids: Vec<String>,
}

pub(super) async fn create_tenant(
    user: CurrentUser,
    State(users): State<SharedUsers>,
    State(catalog): State<SharedCatalog>,
    State(apps): State<crate::app_catalog::SharedAppCatalog>,
    State(products): State<SharedProductRegistry>,
    State(scope): State<SharedTenantScope>,
    State(inv): State<SharedInvalidation>,
    State(audit): State<SharedAudit>,
    Json(body): Json<CreateTenantBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.create")?;
    require_platform_console(&user)?;
    // Single mode is one deployment = one tenant: the reserved `default` row is
    // bootstrapped by the product bootstrap (`align_single_tenant_products`),
    // never created here, and every single-mode invariant (the reserved tenant
    // holds the whole catalog) would break for a second row. Refused before any
    // write, and before the shape/administrator checks, so the answer names the
    // real reason instead of a symptom.
    if *scope == TenantScope::Single {
        return Err(WebError::BadRequest("tenant_mode_single".into()));
    }
    let CreateTenantBody {
        mut tenant,
        product_ids,
        admin_user_ids,
    } = body;
    let admin_user_ids = normalize_admin_user_ids(admin_user_ids);
    // A tenant always comes up with at least one administrator: all tenant
    // authority is product-derived, so a tenant named without one could never
    // be administered. Refused in both scope modes, before anything is written.
    if admin_user_ids.is_empty() {
        return Err(WebError::BadRequest("tenant_admin_required".into()));
    }
    resolve_admin_accounts(users.as_ref(), &admin_user_ids).await?;
    // The first administrator is the provisioning bootstrap: the tenant create
    // transaction guarantees a tenant always comes up with one administrator.
    let bootstrap_user = admin_user_ids.first().cloned();
    tenant.name = tenant.name.trim().to_string();
    tenant.description = tenant.description.map(|value| value.trim().to_string());
    validate_shape(&tenant)?;
    let mut product_ids =
        normalize_product_ids(
            product_ids,
            scope.as_ref(),
            products.snapshot().as_ref(),
            true,
        )?;
    // Every tenant keeps an account-management entry point unless the operator
    // explicitly shipped a deployment without the tenant.admin product.
    if products.snapshot().get(TENANT_ADMIN_PRODUCT).is_some()
        && !product_ids.iter().any(|id| id == TENANT_ADMIN_PRODUCT)
    {
        product_ids.push(TENANT_ADMIN_PRODUCT.into());
        product_ids.sort();
    }
    if tenant.id.trim().is_empty() {
        for _ in 0..5 {
            let candidate = format!("t-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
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
    let now = now_unix();
    tenant.created_at = now;
    tenant.updated_at = now;
    // No tenant without its structural rows: provisioning writes the tenant, its
    // product assignments, the root department and the first membership in the
    // same transaction, and issues no role row. The bootstrap user receives the
    // tenant membership role-less: the system-role sync below only derives role
    // rows, and attaching one to a membership is tenant-access wiring
    // (`AdminGrantContext::apply`).
    let provisioned = provision_new_tenant(
        catalog.as_ref(),
        tenant,
        product_ids.clone(),
        bootstrap_user,
    )
    .await
    .map_err(WebError::Internal)?;
    // Every assigned product (the auto-added account-management one included)
    // derives its tenant system role here, so the new tenant is authorized the
    // moment it exists.
    crate::role_product::sync_tenant_system_roles(
        catalog.as_ref(),
        users.as_ref(),
        inv.as_ref(),
        apps.as_ref(),
        products.hosted(),
        products.snapshot().as_ref(),
        &provisioned.tenant.id,
        &product_ids,
    )
    .await
    .map_err(WebError::Internal)?;
    // Every named administrator — the bootstrap one included — holds the tenant
    // system role of every assigned product. The bootstrap membership comes from
    // the provisioning transaction; the rest are upserted through the same path,
    // so an administrator named later is indistinguishable from the first.
    AdminGrantContext {
        catalog: catalog.as_ref(),
        users: users.as_ref(),
        inv: inv.as_ref(),
    }
    .apply(&provisioned.tenant.id, &product_ids, &admin_user_ids)
    .await
    .map_err(WebError::Internal)?;
    let tenant = provisioned.tenant;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.tenants",
        Some(&tenant.id),
        "create",
        None,
        serde_json::to_value(&tenant).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": tenant })))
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
    State(apps): State<SharedAppCatalog>,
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
            // The tenant's system roles follow the assignments it now holds.
            // Add-only: a product the tenant lost keeps its role until the
            // unassignment cascade removes it, and an unchanged assignment writes
            // nothing.
            crate::role_product::sync_tenant_system_roles(
                catalog.as_ref(),
                users.as_ref(),
                inv.as_ref(),
                apps.as_ref(),
                products.hosted(),
                product_catalog.as_ref(),
                &tenant.id,
                &product_ids,
            )
            .await
            .map_err(WebError::Internal)?;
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
            &owned_products,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::MemoryCatalog;
    use crate::routes::{SharedCatalog, SharedInvalidation, SharedUsers};
    use axum::extract::State;
    use forge_admin_runtime::MemoryAuditLog;
    use forge_auth::{MemoryUserDirectory, UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity};
    use std::sync::Arc;

    #[derive(Default)]
    struct CountingInv {
        revoked: std::sync::Mutex<Vec<String>>,
        bumped: std::sync::Mutex<Vec<String>>,
    }
    impl forge_kernel::core::SessionInvalidation for CountingInv {
        fn revoke_user_sessions<'a>(
            &'a self,
            user_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>>
        {
            self.revoked
                .lock()
                .expect("poison")
                .push(user_id.to_string());
            Box::pin(async move { Ok(()) })
        }

        fn bump_perm_version<'a>(
            &'a self,
            user_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<u64, String>> + Send + 'a>>
        {
            self.bumped
                .lock()
                .expect("poison")
                .push(user_id.to_string());
            Box::pin(async move { Ok(1) })
        }
    }

    fn admin() -> CurrentUser {
        // The deployment console is a platform-domain session: no tenant binding.
        let attrs = AttrMap::new();
        CurrentUser {
            session_id: "s1".into(),
            user: UserAccount {
                id: "root".into(),
                username: "root".into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: vec!["*".into()],
                perm_version: 1,
                deleted: false,
                attrs: attrs.clone(),
                allowed_entries: vec![],
                locale: "en-US".into(),

                is_super_admin: true,
            },
            identity: Identity {
                user_id: Some("root".into()),
                entry: None,
                attrs,
                perm_version: 1,
            },

            tenant: forge_auth::TenantBinding::Global,
        product_id: None,
        }
    }

    fn tenant(id: &str) -> TenantRecord {
        TenantRecord {
            id: id.into(),
            name: format!("Tenant {id}"),
            status: TenantStatus::Active,
            description: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    /// A bootable one-product catalog: tenant CRUD needs a non-empty product
    /// catalog (an empty one no longer starts), and the test assigns no product.
    fn fixture_apps_and_products() -> (SharedAppCatalog, SharedProductRegistry) {
        let apps = crate::app_catalog::AppCatalog::build(
            &[forge_kernel::module::ModuleDescriptor::new(crate::MODULE_ID)
                .module_kind(forge_kernel::module::ModuleKind::Platform)],
            &[(crate::MODULE_ID.into(), crate::platform_application_surface())],
        )
        .expect("apps");
        let products = crate::product_catalog::ProductRegistry::from_catalog(
            crate::product_catalog::ProductCatalog::build(
                vec![crate::product_catalog::Product {
                    id: "platform.console".into(),
                    title: "Platform".into(),
                    apps: vec![crate::PLATFORM_APP_KEY.into()],
                    ..Default::default()
                }],
                &apps,
            )
            .expect("products"),
        );
        (Arc::new(apps), Arc::new(products))
    }

    fn scope_single() -> SharedTenantScope {
        Arc::new(TenantScope::Single)
    }

    fn shell_resolver(catalog: &SharedCatalog) -> crate::SharedShellResolver {
        Arc::new(crate::ShellResolver::new(
            Arc::new(crate::AppShellIndex::default()),
            Arc::new(crate::product_catalog::ProductRegistry::from_catalog(crate::product_catalog::ProductCatalog::default())),
            catalog.clone(),
            TenantScope::Single,
            std::time::Duration::from_secs(60),
        ))
    }

    /// Single mode derives the reserved tenant's assignment from the catalog: an
    /// edit carrying a (typically empty) product list must not clear it, or the
    /// edit would strip the tenant's product-derived system roles.
    #[tokio::test]
    async fn single_mode_tenant_edit_keeps_the_derived_assignment() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        let (apps, products) = fixture_apps_and_products();
        let inv: SharedInvalidation = Arc::new(forge_kernel::core::NoopSessionInvalidation);
        let audit: SharedAudit = Arc::new(MemoryAuditLog::new());
        // The boot shape: the reserved tenant holds the whole catalog.
        catalog
            .update_tenant_with_products(
                tenant(forge_kernel::core::SINGLE_TENANT_ID),
                vec!["platform.console".into()],
            )
            .await
            .unwrap();

        let mut body = tenant(forge_kernel::core::SINGLE_TENANT_ID);
        body.name = "Renamed".into();
        let updated = update_tenant(
            admin(),
            Path(forge_kernel::core::SINGLE_TENANT_ID.into()),
            State(catalog.clone()),
            State(users),
            State(products),
            State(apps),
            State(scope_single()),
            State(inv),
            State(shell_resolver(&catalog)),
            State(audit),
            Json(UpdateTenantBody {
                tenant: body,
                // The console posts an empty list on every single-mode edit.
                product_ids: Some(Vec::new()),
                admin_user_ids: None,
            }),
        )
        .await
        .unwrap();

        assert_eq!(updated.0["data"]["name"], "Renamed");
        assert_eq!(
            catalog
                .list_tenant_products(forge_kernel::core::SINGLE_TENANT_ID.into())
                .await
                .unwrap(),
            vec!["platform.console".to_string()],
            "single mode keeps the catalog-derived assignment"
        );
    }

    #[tokio::test]
    async fn tenant_actor_is_rejected_by_the_deployment_console() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        let mut actor = admin();
        actor.tenant = forge_auth::TenantBinding::tenant("t1");
        actor.user.is_super_admin = false;
        actor.user.permissions = vec!["system.tenant.access".into()];
        let err = list_tenants(
            actor,
            State(catalog),
            State(users),
            Query(BTreeMap::new()),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::Forbidden(ref code) if code == "platform_domain_required"),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn tenant_registry_lifecycle_and_guards() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        let inv: SharedInvalidation = Arc::new(CountingInv::default());
        let audit: SharedAudit = Arc::new(MemoryAuditLog::new());
        let (apps, products) = fixture_apps_and_products();
        // Single mode has exactly one tenant (the reserved row), so the lifecycle
        // of **extra** tenants is a multi-mode surface.
        let scope: SharedTenantScope = Arc::new(TenantScope::Multi);
        // Every create names at least one administrator — the tenant-domain
        // account every create below names. Authority of a fresh tenant is
        // product-derived, so none exists before its first administrator.
        users
            .save(UserAccount {
                id: "creator-admin".into(),
                username: "creator-admin".into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: vec![],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),
                is_super_admin: false,
            })
            .await
            .unwrap();
        let created = create_tenant(
            admin(),
            State(users.clone()),
            State(catalog.clone()),
            State(apps.clone()),
            State(products.clone()),
            State(scope.clone()),
            State(inv.clone()),
            State(audit.clone()),
            Json(CreateTenantBody {
                tenant: tenant("tenant-c"),
                product_ids: vec!["platform.console".into()],
                admin_user_ids: vec!["creator-admin".into()],
            }),
        )
        .await
        .unwrap();
        assert_eq!(created.0["data"]["id"], "tenant-c");

        let listed = list_tenants(
            admin(),
            State(catalog.clone()),
            State(users.clone()),
            Query(BTreeMap::new()),
        )
        .await
        .unwrap();
        assert_eq!(listed.0["total"], 1);

        let created_auto = create_tenant(
            admin(),
            State(users.clone()),
            State(catalog.clone()),
            State(apps.clone()),
            State(products.clone()),
            State(scope.clone()),
            State(inv.clone()),
            State(audit.clone()),
            Json(CreateTenantBody {
                tenant: TenantRecord {
                    id: String::new(),
                    name: "Auto Tenant".into(),
                    status: TenantStatus::Active,
                    description: None,
                    created_at: 0,
                    updated_at: 0,
                },
                product_ids: vec!["platform.console".into()],
                admin_user_ids: vec!["creator-admin".into()],
            }),
        )
        .await
        .unwrap();
        let auto_id = created_auto.0["data"]["id"].as_str().unwrap().to_string();
        assert!(auto_id.starts_with("t-"), "{auto_id}");
        forge_kernel::core::validate_tenant_id(&auto_id).expect("generated tenant id is valid");

        let filtered = list_tenants(
            admin(),
            State(catalog.clone()),
            State(users.clone()),
            Query(BTreeMap::from([("q".to_string(), "auto".to_string())])),
        )
        .await
        .unwrap();
        assert_eq!(filtered.0["total"], 1);
        assert_eq!(filtered.0["data"][0]["id"].as_str().unwrap(), auto_id);

        let mut disabled = tenant("tenant-c");
        disabled.status = TenantStatus::Disabled;
        let updated = update_tenant(
            admin(),
            Path("tenant-c".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(products.clone()),
            State(apps.clone()),
            State(scope.clone()),
            State(inv.clone()),
            State(shell_resolver(&catalog)),
            State(audit.clone()),
            Json(UpdateTenantBody {
                tenant: disabled,
                product_ids: None,
                admin_user_ids: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(updated.0["data"]["status"], "disabled");

        users
            .save(UserAccount {
                id: "u1".into(),
                username: "u1".into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: vec![],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new().set("tenant", "tenant-c"),
                allowed_entries: vec![],
                locale: "en-US".into(),

                is_super_admin: false,
            })
            .await
            .unwrap();
        catalog
            .save_membership(crate::catalog::active_membership(
                "u1",
                "tenant-c",
                Vec::new(),
                None,
            ))
            .await
            .unwrap();
        let err = delete_tenant(
            admin(),
            Path("tenant-c".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(shell_resolver(&catalog)),
            State(audit.clone()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("tenant has users"), "{err:?}");

        let _ = create_tenant(
            admin(),
            State(users.clone()),
            State(catalog.clone()),
            State(apps.clone()),
            State(products.clone()),
            State(scope.clone()),
            State(inv.clone()),
            State(audit.clone()),
            Json(CreateTenantBody {
                tenant: tenant("tenant-d"),
                product_ids: vec!["platform.console".into()],
                admin_user_ids: vec!["creator-admin".into()],
            }),
        )
        .await
        .unwrap();
        // The provisioned administrator membership is the only thing standing
        // between the tenant and deletion; delete refuses a tenant with members.
        catalog
            .delete_membership("creator-admin".into(), "tenant-d".into())
            .await
            .unwrap();
        let _ = delete_tenant(
            admin(),
            Path("tenant-d".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(shell_resolver(&catalog)),
            State(audit.clone()),
        )
        .await
        .unwrap();

        assert!(create_tenant(
            admin(),
            State(users.clone()),
            State(catalog.clone()),
            State(apps.clone()),
            State(products.clone()),
            State(scope.clone()),
            State(inv.clone()),
            State(audit.clone()),
            Json(CreateTenantBody {
                tenant: tenant("Bad/Tenant"),
                product_ids: vec!["platform.console".into()],
                admin_user_ids: vec!["creator-admin".into()],
            }),
        )
        .await
        .is_err());
        let resolver = shell_resolver(&catalog);
        assert!(delete_tenant(
            admin(),
            Path("default".into()),
            State(catalog),
            State(users),
            State(resolver),
            State(audit),
        )
        .await
        .is_err());
    }

    /// Single mode has exactly one tenant: the reserved `default` row is
    /// bootstrapped, never created through the console. The refusal names the
    /// mode and happens before any write — a second row would carry an
    /// assignment the single-mode invariant (the reserved tenant holds the whole
    /// catalog) never derives.
    #[tokio::test]
    async fn single_mode_create_is_refused_before_any_write() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        let inv: SharedInvalidation = Arc::new(CountingInv::default());
        let audit: SharedAudit = Arc::new(MemoryAuditLog::new());
        let (apps, products) = fixture_apps_and_products();
        users
            .save(UserAccount {
                id: "creator-admin".into(),
                username: "creator-admin".into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: vec![],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),
                is_super_admin: false,
            })
            .await
            .unwrap();
        let err = create_tenant(
            admin(),
            State(users),
            State(catalog.clone()),
            State(apps),
            State(products),
            State(scope_single()),
            State(inv),
            State(audit),
            Json(CreateTenantBody {
                tenant: tenant("tenant-c"),
                product_ids: Vec::new(),
                admin_user_ids: vec!["creator-admin".into()],
            }),
        )
        .await
        .unwrap_err();

        assert!(
            matches!(err, WebError::BadRequest(ref code) if code == "tenant_mode_single"),
            "{err:?}"
        );
        assert!(
            catalog.list_tenants().await.unwrap().is_empty(),
            "a refused create writes no tenant"
        );
    }

    /// A create is refused without an administrator, before anything is written:
    /// the product assignment is validated later, the administrator requirement
    /// never. Blank ids collapse into the same empty set.
    #[tokio::test]
    async fn create_requires_an_administrator() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        let inv: SharedInvalidation = Arc::new(CountingInv::default());
        let audit: SharedAudit = Arc::new(MemoryAuditLog::new());
        let (apps, products) = fixture_apps_and_products();
        let scope: SharedTenantScope = Arc::new(TenantScope::Multi);
        for target in [Vec::new(), vec!["   ".to_string()]] {
            let err = create_tenant(
                admin(),
                State(users.clone()),
                State(catalog.clone()),
                State(apps.clone()),
                State(products.clone()),
                State(scope.clone()),
                State(inv.clone()),
                State(audit.clone()),
                Json(CreateTenantBody {
                    tenant: tenant("tenant-c"),
                    product_ids: vec!["platform.console".into()],
                    admin_user_ids: target,
                }),
            )
            .await
            .unwrap_err();
            assert!(
                matches!(err, WebError::BadRequest(ref code) if code == "tenant_admin_required"),
                "{err:?}"
            );
        }
        assert!(
            catalog.list_tenants().await.unwrap().is_empty(),
            "a refused create writes no tenant"
        );
    }
}

#[cfg(test)]
mod product_tests {
    use super::*;
    use crate::app_catalog::AppCatalog;
    use crate::catalog::{
        MembershipStatus, MemoryCatalog, RoleRecord,
    };
    use crate::product_catalog::{Product, ProductCatalog};
    use crate::routes::{SharedCatalog, SharedUsers};
    use forge_admin_runtime::{ApplicationSurface, AuditEntry, MemoryAuditLog, ShellIncludes};
    use forge_auth::{MemoryUserDirectory, UserAccount, UserStatus};
    use forge_kernel::core::AttrMap;
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use std::sync::Arc;

    fn fixture_apps() -> AppCatalog {
        let descriptor =
            |id: &'static str, kind: ModuleKind| ModuleDescriptor::new(id).module_kind(kind);
        let surface = |owner: &str| {
            (
                owner.to_string(),
                ApplicationSurface {
                    title: owner.into(),
                    title_i18n: Default::default(),
                    icon: None,
                    sort: 1,
                    home_path: "/x".into(),
                    includes: ShellIncludes::default(),
                },
            )
        };
        AppCatalog::build(
            &[
                descriptor("forge.module.system", ModuleKind::Platform),
                descriptor("forge.module.mall", ModuleKind::App),
                descriptor("forge.module.cms", ModuleKind::App),
            ],
            &[
                surface("forge.module.system"),
                surface("forge.module.mall"),
                surface("forge.module.cms"),
            ],
        )
        .expect("apps")
    }

    fn fixture_products(apps: &AppCatalog) -> ProductCatalog {
        ProductCatalog::build(
            vec![
                Product {
                    id: "commerce.suite".into(),
                    title: "Commerce".into(),
                    title_i18n: Default::default(),
                    apps: vec!["forge.app.mall".into()],
                    includes: Vec::new(),
                    features: Vec::new(),
                    ..Default::default()
                },
                Product {
                    id: "content.suite".into(),
                    title: "Content".into(),
                    title_i18n: Default::default(),
                    apps: vec!["forge.app.cms".into()],
                    includes: Vec::new(),
                    features: Vec::new(),
                    ..Default::default()
                },
                // A third product so an edit can unassign two at once and keep
                // one, which is how a cascade proves it audits per product.
                Product {
                    id: "support.suite".into(),
                    title: "Support".into(),
                    title_i18n: Default::default(),
                    apps: vec!["forge.app.cms".into()],
                    includes: Vec::new(),
                    features: Vec::new(),
                    ..Default::default()
                },
            ],
            apps,
        )
        .expect("products")
    }

    fn tenant() -> TenantRecord {
        TenantRecord {
            id: "t1".into(),
            name: "T1".into(),
            status: TenantStatus::Active,
            description: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    /// Platform operator creating tenants through the handler.
    fn platform_actor() -> CurrentUser {
        CurrentUser {
            session_id: "s1".into(),
            user: UserAccount {
                id: "root".into(),
                username: "root".into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: vec!["*".into()],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),
                is_super_admin: true,
            },
            identity: forge_kernel::core::Identity::default(),
            tenant: forge_auth::TenantBinding::Global,
            product_id: None,
        }
    }

    /// Create derives the tenant system role of every assigned product — the
    /// auto-added `tenant.admin` included — and binds all of them to the named
    /// administrator's membership.
    #[tokio::test]
    async fn create_tenant_syncs_the_auto_added_tenant_admin_product() {
        let apps = Arc::new(fixture_apps());
        let products = Arc::new(crate::product_catalog::ProductRegistry::from_catalog(
            ProductCatalog::build(
                vec![
                    Product {
                        id: "commerce.suite".into(),
                        title: "Commerce".into(),
                        apps: vec!["forge.app.mall".into()],
                        ..Default::default()
                    },
                    Product {
                        id: TENANT_ADMIN_PRODUCT.into(),
                        title: "Tenant".into(),
                        apps: vec!["forge.app.mall".into()],
                        ..Default::default()
                    },
                ],
                &apps,
            )
            .expect("products"),
        ));
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        users
            .save(UserAccount {
                id: "u1".into(),
                username: "u1".into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: vec![],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new().set("tenant", "t1"),
                allowed_entries: vec![],
                locale: "en-US".into(),
                is_super_admin: false,
            })
            .await
            .unwrap();

        let scope: SharedTenantScope = Arc::new(TenantScope::Multi);
        let inv: SharedInvalidation = Arc::new(forge_kernel::core::NoopSessionInvalidation);
        let audit: SharedAudit = Arc::new(MemoryAuditLog::new());
        let created = create_tenant(
            platform_actor(),
            State(users.clone()),
            State(catalog.clone()),
            State(apps),
            State(products),
            State(scope),
            State(inv),
            State(audit),
            Json(CreateTenantBody {
                tenant: tenant(),
                product_ids: vec!["commerce.suite".into()],
                admin_user_ids: vec!["u1".into()],
            }),
        )
        .await
        .unwrap();
        assert_eq!(created.0["data"]["id"], "t1");

        assert_eq!(
            catalog
                .list_tenant_products("t1".to_string())
                .await
                .unwrap(),
            vec![
                "commerce.suite".to_string(),
                TENANT_ADMIN_PRODUCT.to_string()
            ],
            "every tenant keeps the account-management product"
        );
        let admin_role = catalog
            .get_role(
                "t1".into(),
                crate::role_product::tenant_system_role_id("t1", TENANT_ADMIN_PRODUCT),
            )
            .await
            .unwrap()
            .expect("tenant.admin system role");
        assert!(admin_role.system);
        assert_eq!(admin_role.name, "Tenant管理员");
        assert!(
            catalog
                .get_role(
                    "t1".into(),
                    crate::role_product::tenant_system_role_id("t1", "commerce.suite")
                )
                .await
                .unwrap()
                .is_some(),
            "the explicitly assigned product is derived too"
        );
        let membership = catalog
            .get_membership("u1".into(), "t1".into())
            .await
            .unwrap()
            .expect("bootstrap membership");
        let mut expected = vec![
            crate::role_product::tenant_system_role_id("t1", "commerce.suite"),
            crate::role_product::tenant_system_role_id("t1", TENANT_ADMIN_PRODUCT),
        ];
        expected.sort();
        assert_eq!(
            membership.role_ids, expected,
            "the administrator holds the system role of every assigned product"
        );
    }

    #[test]
    fn single_mode_rejects_any_product() {
        let apps = fixture_apps();
        let products = fixture_products(&apps);
        let err = normalize_product_ids(
            vec!["commerce.suite".into()],
            &TenantScope::Single,
            &products,
            true,
        )
        .unwrap_err();
        assert!(matches!(err, WebError::BadRequest(_)));
    }

    #[test]
    fn multi_mode_requires_at_least_one_product() {
        let apps = fixture_apps();
        let products = fixture_products(&apps);
        let err =
            normalize_product_ids(Vec::new(), &TenantScope::Multi, &products, true).unwrap_err();
        assert!(matches!(err, WebError::BadRequest(_)));
    }

    #[test]
    fn unknown_product_fails() {
        let apps = fixture_apps();
        let products = fixture_products(&apps);
        assert!(normalize_product_ids(
            vec!["gone".into()],
            &TenantScope::Multi,
            &products,
            true
        )
        .is_err());
    }

    #[test]
    fn multi_mode_dedupes_known_products() {
        let apps = fixture_apps();
        let products = fixture_products(&apps);
        let ids = normalize_product_ids(
            vec![
                " commerce.suite ".into(),
                "content.suite".into(),
                "commerce.suite".into(),
            ],
            &TenantScope::Multi,
            &products,
            true,
        )
        .unwrap();
        assert_eq!(ids, vec!["commerce.suite", "content.suite"]);
    }

    #[tokio::test]
    async fn product_change_revokes_all_tenant_member_sessions() {
        #[derive(Default)]
        struct Recorder {
            revoked: std::sync::Mutex<Vec<String>>,
            bumped: std::sync::Mutex<Vec<String>>,
        }
        impl forge_kernel::core::SessionInvalidation for Recorder {
            fn revoke_user_sessions<'a>(
                &'a self,
                user_id: &'a str,
            ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>>
            {
                self.revoked
                    .lock()
                    .expect("poison")
                    .push(user_id.to_string());
                Box::pin(async move { Ok(()) })
            }
            fn bump_perm_version<'a>(
                &'a self,
                user_id: &'a str,
            ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<u64, String>> + Send + 'a>>
            {
                self.bumped
                    .lock()
                    .expect("poison")
                    .push(user_id.to_string());
                Box::pin(async move { Ok(1) })
            }
        }
        fn platform_admin() -> CurrentUser {
            CurrentUser {
                session_id: "s1".into(),
                user: UserAccount {
                    id: "root".into(),
                    username: "root".into(),
                    password: String::new(),
                    status: UserStatus::Active,
                    permissions: vec!["*".into()],
                    perm_version: 1,
                    deleted: false,
                    attrs: AttrMap::new(),
                    allowed_entries: vec![],
                    locale: "en-US".into(),
                    is_super_admin: true,
                },
                identity: forge_kernel::core::Identity::default(),
                tenant: forge_auth::TenantBinding::Global,
            product_id: None,
            }
        }

        let apps = Arc::new(fixture_apps());
        let products = Arc::new(crate::product_catalog::ProductRegistry::from_catalog(
            fixture_products(&apps),
        ));
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        let inv = Arc::new(Recorder::default());
        let audit: SharedAudit = Arc::new(MemoryAuditLog::new());
        let scope: SharedTenantScope = Arc::new(TenantScope::Multi);

        catalog
            .update_tenant_with_products(tenant(), vec!["commerce.suite".into()])
            .await
            .unwrap();
        users
            .save(UserAccount {
                id: "u1".into(),
                username: "u1".into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: vec![],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new().set("tenant", "t1"),
                allowed_entries: vec![],
                locale: "en-US".into(),
                is_super_admin: false,
            })
            .await
            .unwrap();
        catalog
            .save_membership(crate::catalog::active_membership(
                "u1",
                "t1",
                Vec::new(),
                None,
            ))
            .await
            .unwrap();

        let shell_resolver = Arc::new(crate::ShellResolver::new(
            Arc::new(crate::AppShellIndex::default()),
            Arc::new(crate::product_catalog::ProductRegistry::from_catalog(crate::product_catalog::ProductCatalog::default())),
            catalog.clone(),
            TenantScope::Multi,
            std::time::Duration::from_secs(60),
        ));
        let _ = update_tenant(
            platform_admin(),
            Path("t1".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(products),
            State(apps),
            State(scope),
            State(inv.clone()),
            State(shell_resolver),
            State(audit),
            Json(UpdateTenantBody {
                tenant: tenant(),
                product_ids: Some(vec!["content.suite".into()]),
                admin_user_ids: None,
            }),
        )
        .await
        .unwrap();

        assert!(inv
            .revoked
            .lock()
            .expect("poison")
            .iter()
            .any(|id| id == "u1"));
        assert!(inv
            .bumped
            .lock()
            .expect("poison")
            .iter()
            .any(|id| id == "u1"));

        assert_eq!(
            catalog.list_tenant_products("t1".to_string()).await.unwrap(),
            vec!["content.suite".to_string()]
        );
    }
    /// Tenant-domain ordinary account (the shape a tenant administrator has).
    fn tenant_account(id: &str, is_super_admin: bool) -> UserAccount {
        UserAccount {
            id: id.into(),
            username: id.into(),
            password: String::new(),
            status: UserStatus::Active,
            permissions: vec![],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new().set("tenant", "t1"),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_super_admin,
        }
    }

    #[derive(Default)]
    struct Revocations {
        revoked: std::sync::Mutex<Vec<String>>,
    }

    impl forge_kernel::core::SessionInvalidation for Revocations {
        fn revoke_user_sessions<'a>(
            &'a self,
            user_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>>
        {
            self.revoked
                .lock()
                .expect("poison")
                .push(user_id.to_string());
            Box::pin(async move { Ok(()) })
        }

        fn bump_perm_version<'a>(
            &'a self,
            _user_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<u64, String>> + Send + 'a>>
        {
            Box::pin(async move { Ok(1) })
        }
    }

    /// Handler harness: a shippable product catalog plus a platform session, so
    /// create/update run exactly as the router wires them.
    struct Harness {
        catalog: SharedCatalog,
        users: SharedUsers,
        apps: SharedAppCatalog,
        products: SharedProductRegistry,
        inv: Arc<Revocations>,
        shell: crate::SharedShellResolver,
        audit: Arc<MemoryAuditLog>,
    }

    impl Harness {
        fn new() -> Self {
            let apps = Arc::new(fixture_apps());
            let products = Arc::new(crate::product_catalog::ProductRegistry::from_catalog(
                fixture_products(&apps),
            ));
            let catalog: SharedCatalog = MemoryCatalog::shared();
            let shell = Arc::new(crate::ShellResolver::new(
                Arc::new(crate::AppShellIndex::default()),
                Arc::new(crate::product_catalog::ProductRegistry::from_catalog(
                    ProductCatalog::default(),
                )),
                catalog.clone(),
                TenantScope::Multi,
                std::time::Duration::from_secs(60),
            ));
            Self {
                catalog,
                users: Arc::new(MemoryUserDirectory::new()),
                apps,
                products,
                inv: Arc::new(Revocations::default()),
                shell,
                audit: Arc::new(MemoryAuditLog::new()),
            }
        }

        async fn add_user(&self, account: UserAccount) {
            self.users.save(account).await.unwrap();
        }

        async fn create(
            &self,
            product_ids: Vec<String>,
            admin_user_ids: Vec<String>,
        ) -> Result<Json<Value>, WebError> {
            let inv: SharedInvalidation = self.inv.clone();
            let audit: SharedAudit = self.audit.clone();
            let scope: SharedTenantScope = Arc::new(TenantScope::Multi);
            create_tenant(
                platform_actor(),
                State(self.users.clone()),
                State(self.catalog.clone()),
                State(self.apps.clone()),
                State(self.products.clone()),
                State(scope),
                State(inv),
                State(audit),
                Json(CreateTenantBody {
                    tenant: tenant(),
                    product_ids,
                    admin_user_ids,
                }),
            )
            .await
        }

        async fn update(
            &self,
            admin_user_ids: Option<Vec<String>>,
        ) -> Result<Json<Value>, WebError> {
            self.update_for("t1", admin_user_ids).await
        }

        async fn update_for(
            &self,
            tenant_id: &str,
            admin_user_ids: Option<Vec<String>>,
        ) -> Result<Json<Value>, WebError> {
            self.update_with(tenant_id, None, admin_user_ids).await
        }

        /// Update both the product assignment and the administrator set.
        async fn update_with(
            &self,
            tenant_id: &str,
            product_ids: Option<Vec<String>>,
            admin_user_ids: Option<Vec<String>>,
        ) -> Result<Json<Value>, WebError> {
            let inv: SharedInvalidation = self.inv.clone();
            let audit: SharedAudit = self.audit.clone();
            let scope: SharedTenantScope = Arc::new(TenantScope::Multi);
            update_tenant(
                platform_actor(),
                Path(tenant_id.into()),
                State(self.catalog.clone()),
                State(self.users.clone()),
                State(self.products.clone()),
                State(self.apps.clone()),
                State(scope),
                State(inv),
                State(self.shell.clone()),
                State(audit),
                Json(UpdateTenantBody {
                    tenant: tenant(),
                    product_ids,
                    admin_user_ids,
                }),
            )
            .await
        }

        async fn membership(&self, user_id: &str) -> Option<crate::catalog::UserTenantMembership> {
            self.catalog
                .get_membership(user_id.to_string(), "t1".to_string())
                .await
                .unwrap()
        }

        /// Give `user_id` a tenant business role (operator-authored, not product
        /// derived) next to the administrator system role it already holds.
        async fn add_business_role(&self, user_id: &str, role_id: &str) {
            self.catalog
                .save_role(RoleRecord {
                    id: role_id.into(),
                    tenant_id: Some("t1".into()),
                    name: role_id.into(),
                    ..Default::default()
                })
                .await
                .unwrap();
            let mut membership = self.membership(user_id).await.expect("membership");
            membership.role_ids.push(role_id.into());
            membership.role_ids.sort();
            self.catalog.save_membership(membership).await.unwrap();
        }

        /// Give `user_id` a business role **of** `product_id`: an
        /// operator-authored row with product provenance, which the unassignment
        /// cascade has to drop together with its product.
        async fn add_product_business_role(
            &self,
            user_id: &str,
            role_id: &str,
            product_id: &str,
        ) {
            self.catalog
                .save_role(RoleRecord {
                    id: role_id.into(),
                    tenant_id: Some("t1".into()),
                    name: role_id.into(),
                    product_id: Some(product_id.into()),
                    ..Default::default()
                })
                .await
                .unwrap();
            let mut membership = self.membership(user_id).await.expect("membership");
            membership.role_ids.push(role_id.into());
            membership.role_ids.sort();
            self.catalog.save_membership(membership).await.unwrap();
        }

        /// Drain the recorded revocations, so a test about one update does not
        /// read the create path's.
        fn take_revocations(&self) -> Vec<String> {
            std::mem::take(&mut *self.inv.revoked.lock().expect("poison"))
        }

        /// Audit entries of one action on the tenant resource, oldest first.
        fn audits(&self, action: &str) -> Vec<AuditEntry> {
            let mut entries: Vec<AuditEntry> = self
                .audit
                .entries()
                .into_iter()
                .filter(|entry| entry.action == action && entry.resource_id == "system.tenants")
                .collect();
            entries.sort_by_key(|entry| entry.at_unix);
            entries
        }
    }

    /// Every named administrator — the first/bootstrap one included — ends up
    /// holding the tenant system role of every assigned product; blank and
    /// duplicate ids collapse into one membership per account.
    #[tokio::test]
    async fn create_tenant_grants_every_named_admin_the_product_system_role() {
        let h = Harness::new();
        for id in ["a", "b"] {
            h.add_user(tenant_account(id, false)).await;
        }
        let _ = h
            .create(
                vec!["commerce.suite".into()],
                vec!["a".into(), " b ".into(), "a".into(), "   ".into()],
            )
            .await
            .expect("create");

        let system_role = crate::role_product::tenant_system_role_id("t1", "commerce.suite");
        for user in ["a", "b"] {
            let membership = h
                .membership(user)
                .await
                .unwrap_or_else(|| panic!("membership of {user}"));
            assert_eq!(membership.status, MembershipStatus::Active);
            assert_eq!(membership.dept_id.as_deref(), Some("root-t1"));
            assert!(
                membership.role_ids.iter().any(|id| id == &system_role),
                "{user}: {:?}",
                membership.role_ids
            );
        }
        assert_eq!(
            h.catalog
                .list_memberships_for_tenant("t1".into())
                .await
                .unwrap()
                .len(),
            2,
            "blank and duplicate ids collapse into one membership each"
        );
        let revoked = h.inv.revoked.lock().expect("poison").clone();
        for user in ["a", "b"] {
            assert!(revoked.iter().any(|id| id == user), "{user}: {revoked:?}");
        }
    }

    /// A create that names no administrator is refused before anything is
    /// written, in multi mode too — blank ids collapse into the same empty set.
    /// A tenant with no administrator could never be administered, since all of
    /// its authority is product-derived.
    #[tokio::test]
    async fn create_tenant_requires_an_administrator() {
        let h = Harness::new();
        for target in [Vec::new(), vec!["   ".to_string()]] {
            let err = h
                .create(vec!["commerce.suite".into()], target)
                .await
                .unwrap_err();
            assert!(
                matches!(err, WebError::BadRequest(ref code) if code == "tenant_admin_required"),
                "{err:?}"
            );
        }
        assert!(
            h.catalog.list_tenants().await.unwrap().is_empty(),
            "a refused create writes no tenant"
        );
        assert!(
            h.catalog
                .list_tenant_products("t1".into())
                .await
                .unwrap()
                .is_empty(),
            "nor any product assignment"
        );
        assert!(
            h.catalog
                .list_memberships_for_tenant("t1".into())
                .await
                .unwrap()
                .is_empty(),
            "nor any membership"
        );
    }

    /// Update reconciles against the current set: an extra name gains the tenant
    /// system role and the existing administrator keeps it; an absent field
    /// changes nothing at all.
    #[tokio::test]
    async fn update_tenant_adds_admins_and_leaves_unset_untouched() {
        let h = Harness::new();
        for id in ["a", "b", "c"] {
            h.add_user(tenant_account(id, false)).await;
        }
        let _ = h
            .create(vec!["commerce.suite".into()], vec!["a".into()])
            .await
            .expect("create");

        let _ = h
            .update(Some(vec!["a".into(), "b".into()]))
            .await
            .expect("add b");
        let _ = h.update(None).await.expect("no administrator change");

        let system_role = crate::role_product::tenant_system_role_id("t1", "commerce.suite");
        for user in ["a", "b"] {
            let membership = h
                .membership(user)
                .await
                .unwrap_or_else(|| panic!("membership of {user}"));
            assert!(
                membership.role_ids.iter().any(|id| id == &system_role),
                "{user}: {:?}",
                membership.role_ids
            );
        }
        assert!(
            h.membership("c").await.is_none(),
            "an update that names no administrator creates no membership"
        );
    }

    /// Granting the administrator role is add-only: the derived roles merge into
    /// the membership the account already has, so a status the operator disabled
    /// stays disabled and gains no permissions — the grant is inert until the
    /// membership path re-enables it.
    #[tokio::test]
    async fn update_tenant_does_not_reenable_a_disabled_admin() {
        let h = Harness::new();
        for id in ["a", "b"] {
            h.add_user(tenant_account(id, false)).await;
        }
        // b bootstraps the tenant; a is a disabled member without any role.
        let _ = h
            .create(vec!["commerce.suite".into()], vec!["b".into()])
            .await
            .expect("create");
        let mut stored = crate::catalog::active_membership("a", "t1", Vec::new(), None);
        stored.status = MembershipStatus::Disabled;
        stored.permissions = vec!["system.user.access".into()];
        h.catalog.save_membership(stored).await.unwrap();

        let _ = h
            .update(Some(vec!["a".into(), "b".into()]))
            .await
            .expect("grant a");

        let system_role = crate::role_product::tenant_system_role_id("t1", "commerce.suite");
        let membership = h.membership("a").await.expect("membership of a");
        assert_eq!(
            membership.status,
            MembershipStatus::Disabled,
            "naming a member again is not an un-disable"
        );
        assert!(
            membership.role_ids.iter().any(|id| id == &system_role),
            "the derived role still lands on the row: {:?}",
            membership.role_ids
        );
        assert!(
            membership.permissions.is_empty(),
            "a disabled membership materializes no permissions: {:?}",
            membership.permissions
        );
        let account = h.users.find_by_id("a").await.unwrap().expect("account a");
        assert!(
            account.permissions.is_empty(),
            "the account cache gains nothing: {:?}",
            account.permissions
        );
    }

    /// A platform operator is not a tenant account: naming one as an
    /// administrator is refused on both paths instead of writing a membership.
    #[tokio::test]
    async fn platform_operators_cannot_be_tenant_admins() {
        let h = Harness::new();
        h.add_user(tenant_account("root", true)).await;

        let err = h
            .create(vec!["commerce.suite".into()], vec!["root".into()])
            .await
            .unwrap_err();
        assert!(
            matches!(err, WebError::BadRequest(ref code) if code == "platform_admin_membership_exclusive"),
            "{err:?}"
        );
        assert!(
            h.catalog.list_tenants().await.unwrap().is_empty(),
            "a refused create writes no tenant"
        );

        h.add_user(tenant_account("a", false)).await;
        let _ = h
            .create(vec!["commerce.suite".into()], vec!["a".into()])
            .await
            .expect("create with an ordinary administrator");
        let err = h.update(Some(vec!["root".into()])).await.unwrap_err();
        assert!(
            matches!(err, WebError::BadRequest(ref code) if code == "platform_admin_membership_exclusive"),
            "{err:?}"
        );
        // The tenant is resolved first: an unknown tenant answers `NotFound`
        // even when the body names a platform operator.
        let err = h
            .update_for("missing", Some(vec!["root".into()]))
            .await
            .unwrap_err();
        assert!(matches!(err, WebError::NotFound), "{err:?}");
        assert!(h.membership("root").await.is_none());
    }

    /// An explicit empty administrator set is the last-administrator guard: it is
    /// refused before anything is written, so the tenant keeps its administrator
    /// and its assignment.
    #[tokio::test]
    async fn update_tenant_refuses_to_strip_the_last_administrator() {
        let h = Harness::new();
        h.add_user(tenant_account("a", false)).await;
        let _ = h
            .create(vec!["commerce.suite".into()], vec!["a".into()])
            .await
            .expect("create");
        let system_role = crate::role_product::tenant_system_role_id("t1", "commerce.suite");

        // Blank ids collapse into the empty set and hit the same guard, products
        // included: the guard runs before the tenant write.
        for target in [Vec::new(), vec!["   ".to_string()]] {
            let err = h
                .update_with("t1", Some(vec!["content.suite".into()]), Some(target))
                .await
                .unwrap_err();
            assert!(
                matches!(err, WebError::BadRequest(ref code) if code == "tenant_admin_required"),
                "{err:?}"
            );
        }

        let membership = h.membership("a").await.expect("membership of a");
        assert!(
            membership.role_ids.iter().any(|id| id == &system_role),
            "{:?}",
            membership.role_ids
        );
        assert_eq!(
            h.catalog.list_tenant_products("t1".into()).await.unwrap(),
            vec!["commerce.suite".to_string()],
            "a refused update writes no product assignment"
        );
        assert!(h.audits("tenant_admin.remove").is_empty());
        assert!(h.audits("tenant_admin.add").is_empty());
    }

    /// Removing an administrator strips this tenant's system roles, keeps the
    /// business roles and the membership row itself, revokes the account and
    /// writes its removal to the audit trail.
    #[tokio::test]
    async fn update_tenant_removal_strips_system_roles_and_audits() {
        let h = Harness::new();
        for id in ["a", "b"] {
            h.add_user(tenant_account(id, false)).await;
        }
        let _ = h
            .create(
                vec!["commerce.suite".into()],
                vec!["a".into(), "b".into()],
            )
            .await
            .expect("create");
        h.add_business_role("b", "biz-b").await;
        let _ = h.take_revocations();

        let _ = h.update(Some(vec!["a".into()])).await.expect("remove b");

        let system_role = crate::role_product::tenant_system_role_id("t1", "commerce.suite");
        let kept = h
            .membership("b")
            .await
            .expect("a removed administrator keeps the membership row");
        assert_eq!(
            kept.role_ids,
            vec!["biz-b".to_string()],
            "business roles stay, the tenant system roles go"
        );
        assert!(
            h.membership("a")
                .await
                .expect("membership of a")
                .role_ids
                .iter()
                .any(|id| id == &system_role),
            "the target administrator is untouched"
        );

        let revoked = h.take_revocations();
        assert!(revoked.iter().any(|id| id == "b"), "{revoked:?}");
        assert!(
            !revoked.iter().any(|id| id == "a"),
            "an unchanged administrator is not revoked: {revoked:?}"
        );

        let removed = h.audits("tenant_admin.remove");
        assert_eq!(removed.len(), 1, "{removed:?}");
        let entry = &removed[0];
        assert_eq!(entry.record_id.as_deref(), Some("t1"));
        assert_eq!(entry.actor_user_id.as_deref(), Some("root"));
        assert_eq!(
            entry
                .before
                .as_ref()
                .and_then(|value| value.get("user_id"))
                .and_then(Value::as_str),
            Some("b")
        );
        assert!(entry.after.is_none(), "{entry:?}");
        assert!(
            h.audits("tenant_admin.add").is_empty(),
            "a removal is not an addition"
        );
    }

    /// Adding an administrator is granted through the create path's `apply` and
    /// audited per account; an account that already administers the tenant is
    /// not re-audited.
    #[tokio::test]
    async fn update_tenant_add_is_audited() {
        let h = Harness::new();
        for id in ["a", "c"] {
            h.add_user(tenant_account(id, false)).await;
        }
        let _ = h
            .create(vec!["commerce.suite".into()], vec!["a".into()])
            .await
            .expect("create");

        let _ = h
            .update(Some(vec!["a".into(), "c".into()]))
            .await
            .expect("add c");

        let system_role = crate::role_product::tenant_system_role_id("t1", "commerce.suite");
        let membership = h.membership("c").await.expect("membership of c");
        assert_eq!(membership.status, MembershipStatus::Active);
        assert!(
            membership.role_ids.iter().any(|id| id == &system_role),
            "{:?}",
            membership.role_ids
        );
        let added = h.audits("tenant_admin.add");
        assert_eq!(added.len(), 1, "only c is new: {added:?}");
        let entry = &added[0];
        assert_eq!(entry.record_id.as_deref(), Some("t1"));
        assert_eq!(entry.actor_user_id.as_deref(), Some("root"));
        assert!(entry.before.is_none(), "{entry:?}");
        assert_eq!(
            entry
                .after
                .as_ref()
                .and_then(|value| value.get("user_id"))
                .and_then(Value::as_str),
            Some("c")
        );
        assert!(h.audits("tenant_admin.remove").is_empty());
    }

    /// A product change reaches the current administrators: they gain the new
    /// product's tenant system role without being named again, and nothing is
    /// audited as an administrator grant.
    #[tokio::test]
    async fn product_change_extends_current_admins() {
        let h = Harness::new();
        h.add_user(tenant_account("a", false)).await;
        let _ = h
            .create(vec!["commerce.suite".into()], vec!["a".into()])
            .await
            .expect("create");

        let _ = h
            .update_with(
                "t1",
                Some(vec!["commerce.suite".into(), "content.suite".into()]),
                None,
            )
            .await
            .expect("assign the second product");

        let content_role = crate::role_product::tenant_system_role_id("t1", "content.suite");
        let membership = h.membership("a").await.expect("membership of a");
        assert!(
            membership.role_ids.iter().any(|id| id == &content_role),
            "the current administrator gains the new product's system role: {:?}",
            membership.role_ids
        );
        assert!(h.audits("tenant_admin.add").is_empty());
        assert!(h.audits("tenant_admin.remove").is_empty());
    }

    /// A product **swap** keeps counting the administrator the old assignment
    /// had: detection spans the products being lost, so the sole holder of the
    /// lost product's system role still gains the entering product's role — the
    /// edit never ends with nobody the tenant counts.
    #[tokio::test]
    async fn product_swap_extends_the_sole_admin() {
        let h = Harness::new();
        h.add_user(tenant_account("a", false)).await;
        let _ = h
            .create(vec!["commerce.suite".into()], vec!["a".into()])
            .await
            .expect("create");
        let _ = h.take_revocations();

        let _ = h
            .update_with("t1", Some(vec!["content.suite".into()]), None)
            .await
            .expect("swap the product");

        let content_role = crate::role_product::tenant_system_role_id("t1", "content.suite");
        let membership = h.membership("a").await.expect("membership of a");
        assert!(
            membership.role_ids.iter().any(|id| id == &content_role),
            "the sole administrator of the lost product gains the entering one: {:?}",
            membership.role_ids
        );
        assert_eq!(
            h.catalog.list_tenant_products("t1".into()).await.unwrap(),
            vec!["content.suite".to_string()]
        );
        assert!(h.audits("tenant_admin.add").is_empty());
        assert!(h.audits("tenant_admin.remove").is_empty());
    }

    /// On a swap the administrator who only holds the **lost** product's system
    /// role is still counted, so dropping it from the target revokes it — and the
    /// kept administrator gains the entering product without a false add audit.
    #[tokio::test]
    async fn product_swap_revokes_the_admin_that_only_held_the_lost_product() {
        let h = Harness::new();
        for id in ["a", "b"] {
            h.add_user(tenant_account(id, false)).await;
        }
        let _ = h
            .create(vec!["commerce.suite".into()], vec!["a".into(), "b".into()])
            .await
            .expect("create");
        let _ = h.take_revocations();

        let _ = h
            .update_with(
                "t1",
                Some(vec!["content.suite".into()]),
                Some(vec!["b".into()]),
            )
            .await
            .expect("swap and remove a");

        let left = h.membership("a").await.expect("a keeps the membership row");
        assert!(
            left.role_ids.is_empty(),
            "the removed administrator loses the lost product's system role: {:?}",
            left.role_ids
        );
        let content_role = crate::role_product::tenant_system_role_id("t1", "content.suite");
        assert!(
            h.membership("b")
                .await
                .expect("membership of b")
                .role_ids
                .iter()
                .any(|id| id == &content_role),
            "the kept administrator gains the entering product's system role"
        );
        let removed = h.audits("tenant_admin.remove");
        assert_eq!(removed.len(), 1, "{removed:?}");
        assert_eq!(
            removed[0]
                .before
                .as_ref()
                .and_then(|value| value.get("user_id"))
                .and_then(Value::as_str),
            Some("a")
        );
        assert!(
            h.audits("tenant_admin.add").is_empty(),
            "b was already an administrator: extending it is not a grant"
        );
        assert!(h.take_revocations().iter().any(|id| id == "a"));
    }

    /// Unassigning a product cascades: the lost product's tenant system role and
    /// its business roles are deleted, the members holding them are stripped and
    /// revoked once, and the unassignment is audited per product — while the
    /// product the tenant keeps, its role and its holders are untouched.
    #[tokio::test]
    async fn unassigning_a_product_cascades_its_roles() {
        let h = Harness::new();
        for id in ["a", "b", "c"] {
            h.add_user(tenant_account(id, false)).await;
        }
        let _ = h
            .create(
                vec!["commerce.suite".into(), "content.suite".into()],
                vec!["a".into()],
            )
            .await
            .expect("create");
        let commerce_role = crate::role_product::tenant_system_role_id("t1", "commerce.suite");
        let content_role = crate::role_product::tenant_system_role_id("t1", "content.suite");
        // c administers the tenant through the product that stays; b holds a
        // business role of the product that goes away.
        h.catalog
            .save_membership(crate::catalog::active_membership(
                "c",
                "t1",
                vec![content_role.clone()],
                None,
            ))
            .await
            .unwrap();
        h.catalog
            .save_membership(crate::catalog::active_membership(
                "b",
                "t1",
                Vec::new(),
                None,
            ))
            .await
            .unwrap();
        h.add_product_business_role("b", "biz-commerce", "commerce.suite")
            .await;
        let _ = h.take_revocations();

        let _ = h
            .update_with(
                "t1",
                Some(vec!["content.suite".into()]),
                Some(vec!["a".into(), "c".into()]),
            )
            .await
            .expect("unassign commerce");

        assert_eq!(
            h.catalog.list_tenant_products("t1".into()).await.unwrap(),
            vec!["content.suite".to_string()]
        );
        assert!(
            h.catalog
                .get_role("t1".into(), commerce_role)
                .await
                .unwrap()
                .is_none(),
            "the lost product's system role is deleted"
        );
        assert!(
            h.catalog
                .get_role("t1".into(), "biz-commerce".into())
                .await
                .unwrap()
                .is_none(),
            "its business roles are deleted too"
        );
        assert!(
            h.catalog
                .get_role("t1".into(), content_role.clone())
                .await
                .unwrap()
                .is_some(),
            "the kept product's system role stays"
        );

        assert_eq!(
            h.membership("a").await.expect("membership of a").role_ids,
            vec![content_role.clone()],
            "a keeps only the kept product's system role"
        );
        assert_eq!(
            h.membership("c").await.expect("membership of c").role_ids,
            vec![content_role],
            "a holder of the kept product is untouched"
        );
        assert!(
            h.membership("b").await.expect("membership of b").role_ids.is_empty(),
            "the lost product's business role is stripped from its holder"
        );

        // The entitlement propagation already revokes every tenant member on a
        // product change, so the route cannot isolate the cascade's own
        // revocation; `cascade_revokes_each_stripped_account_once` proves that
        // directly. Here the cascade must at least count its holders as revoked.
        let revoked = h.take_revocations();
        for user in ["a", "b"] {
            assert!(revoked.iter().any(|id| id == user), "{user}: {revoked:?}");
        }

        let audits = h.audits("tenant.product.remove");
        assert_eq!(audits.len(), 1, "one entry per unassigned product: {audits:?}");
        let entry = &audits[0];
        assert_eq!(entry.record_id.as_deref(), Some("t1"));
        assert_eq!(entry.actor_user_id.as_deref(), Some("root"));
        assert_eq!(
            entry
                .before
                .as_ref()
                .and_then(|value| value.get("product_id"))
                .and_then(Value::as_str),
            Some("commerce.suite")
        );
        assert!(entry.after.is_none(), "{entry:?}");
        assert!(
            h.audits("tenant_admin.remove").is_empty(),
            "the cascade is not an administrator removal"
        );
        assert!(h.audits("tenant_admin.add").is_empty());
    }

    /// An unchanged assignment cascades nothing: no role is deleted, no holder is
    /// stripped or revoked, and no `tenant.product.remove` entry is audited.
    #[tokio::test]
    async fn an_unchanged_assignment_cascades_nothing() {
        let h = Harness::new();
        for id in ["a", "b"] {
            h.add_user(tenant_account(id, false)).await;
        }
        let _ = h
            .create(
                vec!["commerce.suite".into(), "content.suite".into()],
                vec!["a".into()],
            )
            .await
            .expect("create");
        h.catalog
            .save_membership(crate::catalog::active_membership(
                "b",
                "t1",
                Vec::new(),
                None,
            ))
            .await
            .unwrap();
        h.add_product_business_role("b", "biz-commerce", "commerce.suite")
            .await;
        let commerce_role = crate::role_product::tenant_system_role_id("t1", "commerce.suite");
        let admin_roles = h.membership("a").await.expect("membership of a").role_ids;
        let member_roles = h.membership("b").await.expect("membership of b").role_ids;
        let _ = h.take_revocations();

        let _ = h
            .update_with(
                "t1",
                Some(vec!["commerce.suite".into(), "content.suite".into()]),
                Some(vec!["a".into()]),
            )
            .await
            .expect("re-assign the same set");

        assert!(
            h.catalog
                .get_role("t1".into(), commerce_role)
                .await
                .unwrap()
                .is_some(),
            "a still-assigned product keeps its system role"
        );
        assert!(
            h.catalog
                .get_role("t1".into(), "biz-commerce".into())
                .await
                .unwrap()
                .is_some(),
            "and its business roles"
        );
        assert_eq!(
            h.membership("a").await.expect("membership of a").role_ids,
            admin_roles
        );
        assert_eq!(
            h.membership("b").await.expect("membership of b").role_ids,
            member_roles
        );
        assert!(
            h.take_revocations().is_empty(),
            "an unchanged assignment revokes nobody"
        );
        assert!(h.audits("tenant.product.remove").is_empty());
    }

    /// The cascade on a **pre-written** assignment, with no route in front of it:
    /// the entitlement propagation a product edit runs already revokes every
    /// tenant member, so only a direct call can prove the cascade's own
    /// revocation. Two products are unowned (a system role and a business role
    /// each), one member holds roles of **both**, one holds only a business role,
    /// and one holds the kept product's role next to a role that belongs to no
    /// product.
    ///
    /// The cascade deletes every unowned role, strips every holder, audits one
    /// `tenant.product.remove` per product that lost roles, and revokes each
    /// stripped account exactly **once** — the member stripped twice still
    /// appears a single time. Running it again (a retry after a partial failure,
    /// whose request diff would already be empty) deletes, audits and revokes
    /// nothing: the delete set is derived from state.
    #[tokio::test]
    async fn cascade_revokes_each_stripped_account_once() {
        let h = Harness::new();
        h.catalog
            .save_tenant(TenantRecord {
                id: "t1".into(),
                ..tenant()
            })
            .await
            .unwrap();
        let sys_commerce = crate::role_product::tenant_system_role_id("t1", "commerce.suite");
        let sys_content = crate::role_product::tenant_system_role_id("t1", "content.suite");
        for (id, product_id, system) in [
            (sys_commerce.as_str(), Some("commerce.suite"), true),
            ("biz-commerce", Some("commerce.suite"), false),
            (sys_content.as_str(), Some("content.suite"), true),
            ("biz-content", Some("content.suite"), false),
            ("biz-kept", Some("kept.suite"), false),
            ("biz-plain", None, false),
        ] {
            h.catalog
                .save_role(RoleRecord {
                    id: id.into(),
                    tenant_id: Some("t1".into()),
                    name: id.into(),
                    product_id: product_id.map(Into::into),
                    system,
                    ..Default::default()
                })
                .await
                .unwrap();
        }
        for (user, roles) in [
            ("both", vec![sys_commerce.clone(), "biz-content".to_string()]),
            ("one", vec!["biz-commerce".to_string()]),
            (
                "kept",
                vec!["biz-kept".to_string(), "biz-plain".to_string()],
            ),
        ] {
            h.add_user(tenant_account(user, false)).await;
            h.catalog
                .save_membership(crate::catalog::active_membership(
                    user, "t1", roles, None,
                ))
                .await
                .unwrap();
        }
        let owned = vec!["kept.suite".to_string()];
        // Accounts in service are already materialized. Materialize them here too
        // (the roles carry no menus, so their authorization does not change when
        // they are stripped) and drain those revocations, so what the test
        // observes is the cascade's own revocation, not the refresh's.
        for user in ["both", "one", "kept"] {
            assert!(
                crate::authz_sync::refresh_account_authz(
                    h.catalog.as_ref(),
                    h.users.as_ref(),
                    h.inv.as_ref(),
                    user,
                )
                .await
                .unwrap(),
                "{user}: the first materialization writes the account"
            );
        }
        let _ = h.take_revocations();

        cascade_unassigned_products(
            h.catalog.as_ref(),
            h.users.as_ref(),
            h.inv.as_ref(),
            "t1",
            &owned,
            h.audit.as_ref(),
            "root",
        )
        .await
        .expect("cascade");

        for role in [&sys_commerce, &sys_content] {
            assert!(
                h.catalog
                    .get_role("t1".into(), role.clone())
                    .await
                    .unwrap()
                    .is_none(),
                "{role}: the unowned product's system role is deleted"
            );
        }
        for role in ["biz-commerce", "biz-content"] {
            assert!(
                h.catalog
                    .get_role("t1".into(), role.into())
                    .await
                    .unwrap()
                    .is_none(),
                "{role}: the unowned product's business role is deleted"
            );
        }
        for role in ["biz-kept", "biz-plain"] {
            assert!(
                h.catalog
                    .get_role("t1".into(), role.into())
                    .await
                    .unwrap()
                    .is_some(),
                "{role}: a role of a kept product or of none is never touched"
            );
        }
        assert!(
            h.membership("both")
                .await
                .expect("membership of both")
                .role_ids
                .is_empty(),
            "both holders are stripped from the member holding two unowned roles"
        );
        assert!(h
            .membership("one")
            .await
            .expect("membership of one")
            .role_ids
            .is_empty());
        assert_eq!(
            h.membership("kept").await.expect("membership of kept").role_ids,
            vec!["biz-kept".to_string(), "biz-plain".to_string()],
            "the kept holder is untouched"
        );

        assert_eq!(
            h.take_revocations(),
            vec!["both".to_string(), "one".to_string()],
            "one revocation per stripped account, despite two strips for `both`"
        );
        let audits = h.audits("tenant.product.remove");
        let audited: Vec<&str> = audits
            .iter()
            .map(|entry| {
                entry
                    .before
                    .as_ref()
                    .and_then(|value| value.get("product_id"))
                    .and_then(Value::as_str)
                    .expect("product_id")
            })
            .collect();
        assert_eq!(
            audited,
            vec!["commerce.suite", "content.suite"],
            "one entry per product that lost roles: {audits:?}"
        );
        for entry in &audits {
            assert_eq!(entry.record_id.as_deref(), Some("t1"));
            assert_eq!(entry.actor_user_id.as_deref(), Some("root"));
            assert!(entry.after.is_none(), "{entry:?}");
        }

        // The retry of an edit that already wrote the assignment and most of the
        // cascade: nothing is unowned any more, so nothing happens again.
        cascade_unassigned_products(
            h.catalog.as_ref(),
            h.users.as_ref(),
            h.inv.as_ref(),
            "t1",
            &owned,
            h.audit.as_ref(),
            "root",
        )
        .await
        .expect("retry");
        assert!(
            h.take_revocations().is_empty(),
            "a retry revokes nobody: the delete set is derived from state"
        );
        assert_eq!(
            h.audits("tenant.product.remove").len(),
            2,
            "a retry audits nothing"
        );
    }

    /// The no-op path: every role belongs to an owned product (or to none), so
    /// the cascade writes nothing at all — no delete, no audit, no revocation.
    #[tokio::test]
    async fn cascade_writes_nothing_when_nothing_is_unowned() {
        let h = Harness::new();
        h.catalog
            .save_tenant(TenantRecord {
                id: "t1".into(),
                ..tenant()
            })
            .await
            .unwrap();
        let sys_commerce = crate::role_product::tenant_system_role_id("t1", "commerce.suite");
        h.catalog
            .save_role(RoleRecord {
                id: sys_commerce.clone(),
                tenant_id: Some("t1".into()),
                name: sys_commerce.clone(),
                product_id: Some("commerce.suite".into()),
                system: true,
                ..Default::default()
            })
            .await
            .unwrap();
        h.catalog
            .save_role(RoleRecord {
                id: "biz-plain".into(),
                tenant_id: Some("t1".into()),
                name: "biz-plain".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        h.add_user(tenant_account("a", false)).await;
        h.catalog
            .save_membership(crate::catalog::active_membership(
                "a",
                "t1",
                vec![sys_commerce.clone(), "biz-plain".to_string()],
                None,
            ))
            .await
            .unwrap();

        cascade_unassigned_products(
            h.catalog.as_ref(),
            h.users.as_ref(),
            h.inv.as_ref(),
            "t1",
            &["commerce.suite".to_string()],
            h.audit.as_ref(),
            "root",
        )
        .await
        .expect("no-op cascade");

        assert_eq!(
            h.membership("a").await.expect("membership of a").role_ids,
            vec![sys_commerce.clone(), "biz-plain".to_string()]
        );
        assert!(h
            .catalog
            .get_role("t1".into(), sys_commerce)
            .await
            .unwrap()
            .is_some());
        assert!(h.take_revocations().is_empty());
        assert!(h.audits("tenant.product.remove").is_empty());
    }

    /// One edit that unassigns **two** products audits one
    /// `tenant.product.remove` per product and deletes both products' roles while
    /// the kept product's role — and its holder's — survive.
    #[tokio::test]
    async fn unassigning_two_products_audits_each_once() {
        let h = Harness::new();
        h.add_user(tenant_account("a", false)).await;
        let _ = h
            .create(
                vec![
                    "commerce.suite".into(),
                    "content.suite".into(),
                    "support.suite".into(),
                ],
                vec!["a".into()],
            )
            .await
            .expect("create");
        let _ = h.take_revocations();

        let _ = h
            .update_with(
                "t1",
                Some(vec!["support.suite".into()]),
                Some(vec!["a".into()]),
            )
            .await
            .expect("unassign two products");

        for product in ["commerce.suite", "content.suite"] {
            let role = crate::role_product::tenant_system_role_id("t1", product);
            assert!(
                h.catalog
                    .get_role("t1".into(), role)
                    .await
                    .unwrap()
                    .is_none(),
                "{product}: the unassigned product's role is deleted"
            );
        }
        let support_role = crate::role_product::tenant_system_role_id("t1", "support.suite");
        assert!(
            h.catalog
                .get_role("t1".into(), support_role.clone())
                .await
                .unwrap()
                .is_some(),
            "the kept product's role stays"
        );
        assert_eq!(
            h.membership("a").await.expect("membership of a").role_ids,
            vec![support_role],
            "the administrator keeps only the kept product's role"
        );

        let audits = h.audits("tenant.product.remove");
        let audited: Vec<&str> = audits
            .iter()
            .map(|entry| {
                entry
                    .before
                    .as_ref()
                    .and_then(|value| value.get("product_id"))
                    .and_then(Value::as_str)
                    .expect("product_id")
            })
            .collect();
        assert_eq!(
            audited,
            vec!["commerce.suite", "content.suite"],
            "one entry per unassigned product: {audits:?}"
        );
        assert!(h.audits("tenant_admin.remove").is_empty());
        assert!(h.audits("tenant_admin.add").is_empty());
    }

    /// A product-only edit (`admin_user_ids: None`) reaches the cascade too: the
    /// current administrators keep the kept product's role and lose the
    /// unassigned one's, without an administrator audit.
    #[tokio::test]
    async fn a_product_only_edit_cascades_the_unassigned_product() {
        let h = Harness::new();
        h.add_user(tenant_account("a", false)).await;
        let _ = h
            .create(
                vec!["commerce.suite".into(), "content.suite".into()],
                vec!["a".into()],
            )
            .await
            .expect("create");
        let _ = h.take_revocations();

        let _ = h
            .update_with("t1", Some(vec!["content.suite".into()]), None)
            .await
            .expect("product-only edit");

        let commerce_role = crate::role_product::tenant_system_role_id("t1", "commerce.suite");
        let content_role = crate::role_product::tenant_system_role_id("t1", "content.suite");
        assert!(
            h.catalog
                .get_role("t1".into(), commerce_role)
                .await
                .unwrap()
                .is_none(),
            "the unassigned product's role is deleted"
        );
        assert!(
            h.catalog
                .get_role("t1".into(), content_role.clone())
                .await
                .unwrap()
                .is_some(),
            "the kept product's role stays"
        );
        assert_eq!(
            h.membership("a").await.expect("membership of a").role_ids,
            vec![content_role],
            "the current administrator loses only the unassigned product's role"
        );
        assert_eq!(h.audits("tenant.product.remove").len(), 1);
        assert!(
            h.audits("tenant_admin.remove").is_empty(),
            "no administrator list was edited"
        );
        assert!(h.audits("tenant_admin.add").is_empty());
    }

    /// A removal strips the tenant system roles of **every** owned product, not
    /// just the first one.
    #[tokio::test]
    async fn removal_strips_the_system_roles_of_every_product() {
        let h = Harness::new();
        for id in ["a", "b"] {
            h.add_user(tenant_account(id, false)).await;
        }
        let _ = h
            .create(
                vec!["commerce.suite".into(), "content.suite".into()],
                vec!["a".into(), "b".into()],
            )
            .await
            .expect("create");

        let _ = h.update(Some(vec!["a".into()])).await.expect("remove b");

        assert!(
            h.membership("b")
                .await
                .expect("membership of b")
                .role_ids
                .is_empty(),
            "no system role of any owned product survives"
        );
        let kept = h.membership("a").await.expect("membership of a").role_ids;
        for product in ["commerce.suite", "content.suite"] {
            let role = crate::role_product::tenant_system_role_id("t1", product);
            assert!(kept.iter().any(|id| id == &role), "{product}: {kept:?}");
        }
        assert_eq!(h.audits("tenant_admin.remove").len(), 1);
    }

    /// A removed administrator keeps the membership row and its business role, so
    /// naming it again is an ordinary grant: it regains the system roles next to
    /// what it kept.
    #[tokio::test]
    async fn a_removed_admin_can_be_granted_again() {
        let h = Harness::new();
        for id in ["a", "b"] {
            h.add_user(tenant_account(id, false)).await;
        }
        let _ = h
            .create(vec!["commerce.suite".into()], vec!["a".into(), "b".into()])
            .await
            .expect("create");
        h.add_business_role("b", "biz-b").await;
        let _ = h.update(Some(vec!["a".into()])).await.expect("remove b");
        assert_eq!(
            h.membership("b").await.expect("membership of b").role_ids,
            vec!["biz-b".to_string()]
        );

        let _ = h
            .update(Some(vec!["a".into(), "b".into()]))
            .await
            .expect("grant b again");

        let system_role = crate::role_product::tenant_system_role_id("t1", "commerce.suite");
        let membership = h.membership("b").await.expect("membership of b");
        assert_eq!(membership.status, MembershipStatus::Active);
        assert!(
            membership.role_ids.iter().any(|id| id == &system_role),
            "{:?}",
            membership.role_ids
        );
        assert!(
            membership.role_ids.iter().any(|id| id == "biz-b"),
            "the kept business role stays: {:?}",
            membership.role_ids
        );
        assert_eq!(h.audits("tenant_admin.add").len(), 1);
        assert_eq!(h.audits("tenant_admin.remove").len(), 1);
    }

    /// Membership status is not a filter: a disabled administrator still counts
    /// as a holder — a product change extends it and a removal revokes and audits
    /// it. The guard and the reconciliation prove *a holder exists*, never that
    /// it is usable (report §3).
    #[tokio::test]
    async fn a_disabled_admin_still_counts() {
        let h = Harness::new();
        for id in ["a", "b"] {
            h.add_user(tenant_account(id, false)).await;
        }
        let _ = h
            .create(vec!["commerce.suite".into()], vec!["a".into()])
            .await
            .expect("create");
        let mut membership = h.membership("a").await.expect("membership of a");
        membership.status = MembershipStatus::Disabled;
        h.catalog.save_membership(membership).await.unwrap();
        let _ = h.take_revocations();

        // A product-only edit still reaches the disabled administrator.
        let _ = h
            .update_with(
                "t1",
                Some(vec!["commerce.suite".into(), "content.suite".into()]),
                None,
            )
            .await
            .expect("extend the current administrator");

        let content_role = crate::role_product::tenant_system_role_id("t1", "content.suite");
        let membership = h.membership("a").await.expect("membership of a");
        assert_eq!(
            membership.status,
            MembershipStatus::Disabled,
            "extending a holder never re-enables it"
        );
        assert!(
            membership.role_ids.iter().any(|id| id == &content_role),
            "the disabled holder is counted and extended: {:?}",
            membership.role_ids
        );

        // Naming it away revokes it: a disabled holder is still a holder.
        let _ = h.update(Some(vec!["b".into()])).await.expect("remove a");
        assert!(
            h.membership("a")
                .await
                .expect("membership of a")
                .role_ids
                .is_empty()
        );
        assert_eq!(h.audits("tenant_admin.remove").len(), 1);
    }

    /// Every list row carries its tenant's administrators: the members holding
    /// the tenant system role of any assigned product, ordered by id, with
    /// usernames resolved through the users directory. A holder the directory
    /// does not know keeps its id; a **disabled** holder is still reported; a
    /// member without a product system role and a tenant without an assignment
    /// both report an empty set.
    #[tokio::test]
    async fn list_tenants_reports_the_administrators_of_every_row() {
        let h = Harness::new();
        let mut alice = tenant_account("a", false);
        alice.username = "alice".into();
        let mut bob = tenant_account("b", false);
        bob.username = "bob".into();
        h.add_user(alice).await;
        h.add_user(bob).await;
        // Naming b before a proves the row orders by id, not by request order.
        let _ = h
            .create(
                vec!["commerce.suite".into()],
                vec!["b".into(), "a".into()],
            )
            .await
            .expect("create");
        // A member without a product system role is not an administrator.
        h.catalog
            .save_membership(crate::catalog::active_membership(
                "c",
                "t1",
                Vec::new(),
                None,
            ))
            .await
            .unwrap();
        // A holder without a directory account keeps its id in both columns.
        let system_role = crate::role_product::tenant_system_role_id("t1", "commerce.suite");
        h.catalog
            .save_membership(crate::catalog::active_membership(
                "ghost",
                "t1",
                vec![system_role.clone()],
                None,
            ))
            .await
            .unwrap();
        // A **disabled** holder is still reported: the predicate counts role ids,
        // not membership status (the writes treat it the same way).
        let mut disabled =
            crate::catalog::active_membership("sleepy", "t1", vec![system_role], None);
        disabled.status = MembershipStatus::Disabled;
        h.catalog.save_membership(disabled).await.unwrap();
        // A tenant with no assignment has no product-derived administrator.
        h.catalog
            .save_tenant(TenantRecord {
                id: "t2".into(),
                name: "T2".into(),
                ..tenant()
            })
            .await
            .unwrap();

        let listed = list_tenants(
            platform_actor(),
            State(h.catalog.clone()),
            State(h.users.clone()),
            Query(BTreeMap::new()),
        )
        .await
        .expect("list");
        let row = |id: &str| -> Value {
            listed.0["data"]
                .as_array()
                .expect("rows")
                .iter()
                .find(|row| row["id"] == id)
                .unwrap_or_else(|| panic!("row {id}"))
                .clone()
        };
        assert_eq!(
            row("t1")["admin_user_ids"],
            json!(["a", "b", "ghost", "sleepy"])
        );
        assert_eq!(
            row("t1")["admin_usernames"],
            json!(["alice", "bob", "ghost", "sleepy"]),
            "a missing directory account falls back to its id"
        );
        assert_eq!(row("t1")["user_count"], 5);
        assert_eq!(row("t2")["admin_user_ids"], json!([]));
        assert_eq!(row("t2")["admin_usernames"], json!([]));
    }
}
