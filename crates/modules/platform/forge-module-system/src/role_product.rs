//! Product-derived system roles (role productization).
//!
//! Every product owns one seeded administrator role per identity domain: the
//! deployment domain gets `sys:{product}` and each tenant assigned to the
//! product gets `{tenant}:sys:{product}`. Both roles are pure derivations of
//! the product definition — the menu ceiling is recomputed whenever the
//! product changes, never edited by hand.
//!
//! The two domains are not symmetric: [`product_menus`] is the domain-agnostic
//! ceiling, and the tenant role additionally drops every
//! [`is_platform_only_menu`](crate::platform_only_menus::is_platform_only_menu)
//! node — the same predicate, and therefore the same policy, the role console's
//! [`validate_tenant_menu_grants`](crate::platform_only_menus::validate_tenant_menu_grants)
//! enforces on every hand-written tenant role.
//!
//! The ids are the stable primary keys (role *names* may collide and gain a
//! suffix, ids never do).

use crate::app_catalog::{filter_menu_ids_by_apps, resolve_menu_owner_id, AppCatalog};
use crate::authz_sync::{
    delete_role_with_holders, resync_platform_role_holders,
    resync_platform_role_holders_after_removal, resync_role_holders,
};
use crate::catalog::{CatalogStore, MembershipStatus, MenuRecord, RoleRecord, RoleScope};
use crate::platform_only_menus::is_platform_only_menu;
use crate::product_catalog::{HostedFeatures, Product, ProductCatalog, ProductMenuMode};
use crate::role_model::{DataScope, RoleStatus};
use forge_auth::UserDirectory;
use forge_kernel::core::SessionInvalidation;
use std::collections::{BTreeSet, HashMap};

/// Name suffix of a product's generated administrator role.
const SYSTEM_ROLE_NAME_SUFFIX: &str = "管理员";

/// Deterministic id of a product's deployment-domain system role.
pub fn deployment_system_role_id(product_id: &str) -> String {
    format!("sys:{product_id}")
}

/// Deterministic id of a product's tenant-domain system role.
pub fn tenant_system_role_id(tenant_id: &str, product_id: &str) -> String {
    format!("{tenant_id}:sys:{product_id}")
}

/// Readable base name of a product's system role: `<title>管理员`.
fn base_name(product: &Product) -> String {
    format!("{}{SYSTEM_ROLE_NAME_SUFFIX}", product.title)
}

/// Menu nodes granted by a product, sorted and free of duplicates.
///
/// - `Explicit`: the configured ids plus their whole subtree (the buttons that
///   carry the write codes) and their ancestor directories
///   ([`Product::expanded_menu_ids`]), restricted to nodes that exist (a stale
///   id — or an ancestor missing from `menus` — is dropped, never fatal).
/// - `All`: every menu of the product's applications, via
///   [`filter_menu_ids_by_apps`] (same predicate as the menu tree). Directories
///   and buttons are included — the role stores the full ceiling, not just
///   navigable leaves.
///
/// Both modes drop menus owned by a Hosted module the product does not install
/// ([`Product::features`]): a hosted module outside the product's features is not
/// part of its shell, so its menus never enter the ceiling. Ownership follows
/// [`resolve_menu_owner_id`] — an owner-less row inherits its nearest ancestor's
/// module. A leftover ancestor directory of a dropped leaf is harmless (it grants
/// nothing on its own; projection drops empty dirs).
///
/// `enabled` is not a filter: a disabled node still belongs to the ceiling and
/// grants nothing until it is re-enabled.
pub fn product_menus(
    product: &Product,
    apps: &AppCatalog,
    hosted: &HostedFeatures,
    menus: &[MenuRecord],
) -> Vec<String> {
    let by_id: HashMap<String, MenuRecord> = menus
        .iter()
        .map(|menu| (menu.id.clone(), menu.clone()))
        .collect();
    // `product.apps` is a Vec; build the set once so membership is O(log n).
    let app_keys: BTreeSet<String> = product.apps.iter().cloned().collect();
    let features: BTreeSet<&str> = product.features.iter().map(String::as_str).collect();
    let installed = |menu: &MenuRecord| -> bool {
        match resolve_menu_owner_id(
            menu.id.as_str(),
            menu.owner_id.as_deref(),
            menu.parent_id.as_deref(),
            &by_id,
        ) {
            Some(owner) => {
                !hosted.enabled.contains(owner.as_str()) || features.contains(owner.as_str())
            }
            None => true,
        }
    };
    let ids: BTreeSet<String> = match product.menu_mode {
        ProductMenuMode::Explicit => product
            .expanded_menu_ids(&by_id)
            .into_iter()
            .filter(|id| by_id.get(id).is_some_and(|menu| installed(menu)))
            .collect(),
        ProductMenuMode::All => filter_menu_ids_by_apps(menus, &app_keys, apps)
            .into_iter()
            .filter(|id| by_id.get(id).is_some_and(|menu| installed(menu)))
            .collect(),
    };
    ids.into_iter().collect()
}

/// The ceiling a **tenant**-domain role may carry: the product ceiling
/// without the menus only the platform domain may grant.
///
/// The predicate is [`is_platform_only_menu`] — the same one
/// [`validate_tenant_menu_grants`](crate::platform_only_menus::validate_tenant_menu_grants)
/// applies to every hand-written tenant role write. A derived role is built here
/// rather than by the role console, so it has to enforce the policy itself:
/// otherwise a product whose explicit scope names the platform application would
/// hand its tenants `dashboard` / `system.tenants` / `monitor.*` purely by
/// derivation. Deployment roles keep the full product ceiling.
///
/// The role console reuses this function (`pub(crate)`) for its own ceiling, so
/// a hand-written tenant role and the tenant's system role have exactly one
/// policy.
pub(crate) fn tenant_menu_ceiling(ceiling: &[String]) -> Vec<String> {
    ceiling
        .iter()
        .filter(|id| !is_platform_only_menu(id))
        .cloned()
        .collect()
}

/// Display name of a product's system role: `<title>管理员`.
///
/// Names are not unique per domain, so a collision with an existing name keeps
/// the readable form and appends the stable product id (`<title>管理员 ·
/// <product_id>`). The role id stays the identity either way.
pub fn system_role_display_name<'a>(
    product: &Product,
    taken: impl Iterator<Item = &'a str>,
) -> String {
    let base = base_name(product);
    let mut taken = taken;
    if !taken.any(|name| name == base) {
        return base;
    }
    format!("{base} · {}", product.id)
}

/// Build the generated administrator role of `product` for one identity domain.
///
/// The role is `system` (recomputed from the product), active, and scoped to
/// its own records: no role row is the wildcard. `tenant_id` is
/// ignored for [`RoleScope::Deployment`]; a tenant role must supply a non-empty
/// one (whitespace is trimmed) — passing `None`/`""` is a programming error and
/// panics rather than emitting a role `validate_role_domain` would reject
/// (`role.tenant.required`) with an unusable `":sys:{product}"` primary key.
pub fn build_system_role(
    scope: RoleScope,
    tenant_id: Option<&str>,
    product: &Product,
    menus: Vec<String>,
    now: u64,
) -> RoleRecord {
    let (id, tenant_id) = match scope {
        RoleScope::Deployment => (deployment_system_role_id(&product.id), None),
        RoleScope::Tenant => {
            let tenant = tenant_id
                .map(str::trim)
                .filter(|tenant| !tenant.is_empty())
                .unwrap_or_else(|| {
                    panic!(
                        "build_system_role: tenant role of product `{}` requires a non-empty tenant id",
                        product.id
                    )
                });
            (
                tenant_system_role_id(tenant, &product.id),
                Some(tenant.to_string()),
            )
        }
    };
    RoleRecord {
        id,
        scope,
        tenant_id,
        product_id: Some(product.id.clone()),
        system: true,
        name: system_role_display_name(product, std::iter::empty()),
        menu_ids: menus,
        remark: None,
        data_scope: DataScope::SelfOnly,
        dept_ids: Vec::new(),
        status: RoleStatus::Active,
        sort: 0,
        created_at: now,
        updated_at: now,
    }
}

/// Re-derive every system role of `product` and clamp its business roles to the
/// new menu ceiling.
///
/// One product save rewrites:
/// - the deployment role `sys:{product}`, held by platform memberships;
/// - one `{tenant}:sys:{product}` role per tenant the product is assigned to;
/// - the grants of the product's **business** roles (`product_id` set, `system`
///   false, both domains): nodes outside the new ceiling are removed, the rest
///   keeps its configured order.
///
/// and it removes the `{tenant}:sys:{product}` role of every tenant that is **no
/// longer** assigned to the product (holders stripped first, like product
/// delete): the ceiling those rows carry is a derivation of an assignment that
/// no longer exists.
///
/// Domain asymmetry: the deployment role carries the full [`product_menus`]
/// ceiling, the tenant roles carry [`tenant_menu_ceiling`] of it.
///
/// The ordering is load-bearing: the ceiling is computed first, the role is
/// built from it, an existing role keeps its `created_at`, the row is stored,
/// and only then are its holders re-materialized. A derived role therefore
/// never carries a menu outside the ceiling, and no session keeps a grant the
/// product dropped.
///
/// The deployment-wide role set is read **once** ([`CatalogStore::list_all_roles`])
/// and sliced per domain; the deployment domain, every tenant domain and the
/// business-role clamp share that snapshot, so one save costs one role read no
/// matter how many tenants hold the product. Name collisions stay per domain —
/// a tenant's name island is its own role set, exactly as the per-domain reads
/// defined it.
///
/// # Atomicity (accepted order)
///
/// The product row is persisted **before** this runs (the product store owns its
/// own transaction), so a derivation failure leaves a stored product whose roles
/// lag behind. That order is accepted, not papered over:
/// - **update heals**: every product save re-derives unconditionally, so the next
///   save repairs a half-written sync;
/// - **create retry is a 409**: retrying the create answers `product already
///   exists` (the row is there); the operator saves the existing product, which
///   is the update path above and heals.
///
/// The reverse direction is unreachable: roles are deleted only after the
/// product row is gone, so no role outlives its product.
///
/// Returns the number of system roles written (withdrawn tenant roles are
/// removed, not counted). A re-sync that derives identical content is not a
/// write (no `updated_at` bump, no holder resync), so saving an untouched
/// product is a no-op.
pub async fn sync_product_system_roles(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    apps: &AppCatalog,
    hosted: &HostedFeatures,
    product: &Product,
) -> Result<usize, String> {
    let menus = catalog.list_menus().await?;
    let ceiling = product_menus(product, apps, hosted, &menus);
    let now = forge_auth::unix_now();
    // One read for every domain: the deployment name set, each tenant's name
    // set and the business-role clamp are slices of the same snapshot.
    let all = catalog.list_all_roles().await?;
    let mut written = 0;

    let deployment_id = deployment_system_role_id(&product.id);
    let platform_roles: Vec<&RoleRecord> = all
        .iter()
        .filter(|existing| existing.scope == RoleScope::Deployment)
        .collect();
    let mut role = build_system_role(RoleScope::Deployment, None, product, ceiling.clone(), now);
    role.name = system_role_display_name(
        product,
        platform_roles
            .iter()
            .filter(|existing| existing.id != deployment_id)
            .map(|existing| existing.name.as_str()),
    );
    let previous = platform_roles
        .iter()
        .find(|existing| existing.id == deployment_id)
        .copied();
    if store_derived_role(catalog, role, previous).await? {
        written += 1;
        resync_platform_role_holders(catalog, users, inv, &deployment_id).await?;
    }

    let assigned: BTreeSet<String> = catalog
        .list_all_tenant_products()
        .await?
        .into_iter()
        .filter(|(_, product_id)| product_id == &product.id)
        .map(|(tenant_id, _)| tenant_id)
        .collect();
    let tenant_ceiling = tenant_menu_ceiling(&ceiling);
    for tenant_id in &assigned {
        let role_id = tenant_system_role_id(tenant_id, &product.id);
        let tenant_roles: Vec<&RoleRecord> = all
            .iter()
            .filter(|existing| {
                existing.scope == RoleScope::Tenant
                    && existing.tenant_id.as_deref() == Some(tenant_id.as_str())
            })
            .collect();
        let mut role = build_system_role(
            RoleScope::Tenant,
            Some(tenant_id),
            product,
            tenant_ceiling.clone(),
            now,
        );
        role.name = system_role_display_name(
            product,
            tenant_roles
                .iter()
                .filter(|existing| existing.id != role_id)
                .map(|existing| existing.name.as_str()),
        );
        let previous = tenant_roles
            .iter()
            .find(|existing| existing.id == role_id)
            .copied();
        if store_derived_role(catalog, role, previous).await? {
            written += 1;
            resync_role_holders(catalog, users, inv, tenant_id, &role_id).await?;
        }
    }

    // A tenant unassigned from the product keeps no derived role. Strip the
    // holders first (the same helper the delete path uses) so no session keeps
    // the grants, then drop the row. The deployment role is not tenant-scoped
    // and never reaches this arm.
    for role in &all {
        let Some(tenant_id) = role.tenant_id.as_deref() else {
            continue;
        };
        if role.scope != RoleScope::Tenant
            || !role.system
            || role.product_id.as_deref() != Some(product.id.as_str())
            || assigned.contains(tenant_id)
        {
            continue;
        }
        delete_role_with_holders(catalog, users, inv, tenant_id, &role.id).await?;
    }

    // Business roles keep their operator configuration; only grants the product
    // no longer contains are withdrawn.
    let ceiling: BTreeSet<&str> = ceiling.iter().map(String::as_str).collect();
    for mut role in all
        .iter()
        .filter(|role| !role.system && role.product_id.as_deref() == Some(product.id.as_str()))
        .cloned()
    {
        let kept: Vec<String> = role
            .menu_ids
            .iter()
            .filter(|menu_id| ceiling.contains(menu_id.as_str()))
            .cloned()
            .collect();
        if kept == role.menu_ids {
            continue;
        }
        role.menu_ids = kept;
        role.updated_at = now;
        let role_id = role.id.clone();
        let tenant_id = role.tenant_id.clone();
        catalog.save_role(role).await?;
        match tenant_id {
            Some(tenant_id) => {
                resync_role_holders(catalog, users, inv, &tenant_id, &role_id).await?;
            }
            None => {
                resync_platform_role_holders(catalog, users, inv, &role_id).await?;
            }
        }
    }
    Ok(written)
}

/// Derive the tenant-domain system role of every product `tenant_id` holds.
///
/// Called when a tenant's product assignments are written (create and edit), so
/// a tenant never waits for the next product save to receive the roles of the
/// products it was just granted. Each product gets `{tenant}:sys:{product}`
/// carrying [`tenant_menu_ceiling`] of [`product_menus`] — the same derivation
/// the product save uses, policy included.
///
/// Add-only and idempotent by contract:
/// - only the products named in `product_ids` are derived — a product the tenant
///   no longer holds keeps its role until the unassignment cascade removes it;
/// - an existing role keeps its `created_at`, and a role that re-derives
///   identical content is not written (no `updated_at` bump, no holder resync),
///   so a re-run of an unchanged assignment returns 0.
///
/// The name island is the tenant's own role set, resolved like the product save:
/// every existing name competes (a hand-written role's, another product's, or
/// one already chosen earlier in this pass), and a product drops only its **own**
/// current name right before it resolves. A stable role therefore keeps its bare
/// name against a same-titled newcomer whose id sorts first — the newcomer takes
/// the id suffix, never the reverse — and a name taken in this pass is reserved
/// for the products that follow (deterministic, sorted-by-id order).
///
/// A product id outside `products` is an error, never skipped: an assignment row
/// naming an unknown product is a broken state to surface, not to paper over.
/// An empty assignment writes nothing.
///
/// Returns the number of roles written.
pub async fn sync_tenant_system_roles(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    apps: &AppCatalog,
    hosted: &HostedFeatures,
    products: &ProductCatalog,
    tenant_id: &str,
    product_ids: &[String],
) -> Result<usize, String> {
    let tenant_id = tenant_id.trim();
    // Resolve the whole assignment before the first write: a bad id must leave
    // the tenant untouched, not half-derived.
    let mut resolved: Vec<&Product> = Vec::new();
    for product_id in product_ids
        .iter()
        .map(|id| id.trim())
        .collect::<BTreeSet<_>>()
    {
        let product = products
            .get(product_id)
            .ok_or_else(|| format!("tenant sync: product `{product_id}` is not in the catalog"))?;
        resolved.push(product);
    }
    if resolved.is_empty() {
        return Ok(0);
    }

    let menus = catalog.list_menus().await?;
    let now = forge_auth::unix_now();
    let existing = catalog.list_roles(tenant_id.to_string()).await?;
    // Every existing name is competition, including the rows this pass rewrites:
    // each product drops only its own current name before resolving, so a stable
    // role never loses its bare name to a same-titled newcomer whose id sorts
    // first. A resolved name is reserved for the products that follow.
    let mut taken: Vec<String> = existing.iter().map(|role| role.name.clone()).collect();
    let mut written = 0;
    for product in resolved {
        let role_id = tenant_system_role_id(tenant_id, &product.id);
        let previous = existing.iter().find(|role| role.id == role_id);
        // A role never competes with the name it already owns.
        let own_name = previous.and_then(|role| taken.iter().position(|name| name == &role.name));
        if let Some(index) = own_name {
            taken.remove(index);
        }
        let mut role = build_system_role(
            RoleScope::Tenant,
            Some(tenant_id),
            product,
            tenant_menu_ceiling(&product_menus(product, apps, hosted, &menus)),
            now,
        );
        role.name = system_role_display_name(product, taken.iter().map(String::as_str));
        // Reserve the name so a second product of this pass resolves its own
        // collision against it.
        taken.push(role.name.clone());
        if store_derived_role(catalog, role, previous).await? {
            written += 1;
            resync_role_holders(catalog, users, inv, tenant_id, &role_id).await?;
        }
    }
    Ok(written)
}

/// Delete **every** role bound to `product` in both identity domains, stripping
/// it from its holders first.
///
/// The product row is already gone when this runs, so nothing re-derives its
/// roles and no role may keep referencing it — a leftover row would keep
/// granting menus of a product that no longer exists and could never be edited
/// again (the product is unknown to the console). System and business roles are
/// therefore both removed; only a role of another product (or a product-less
/// role) survives.
///
/// Returns the number of deleted roles.
pub async fn delete_product_roles(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    product_id: &str,
) -> Result<usize, String> {
    let mut deleted = 0;
    for role in catalog.list_all_roles().await? {
        if role.product_id.as_deref() != Some(product_id) {
            continue;
        }
        delete_role_rows(catalog, users, inv, &role).await?;
        deleted += 1;
    }
    Ok(deleted)
}

/// Delete **every** role whose `product_id` names a product the boot catalog no
/// longer knows, in both identity domains, stripping each from its holders
/// first.
///
/// The product delete and its role cascade are not one transaction: the product
/// row is removed first (its store owns that transaction) and
/// [`delete_product_roles`] runs after it, so a failure in between — or a crash
/// — can leave roles referencing a product that no longer exists. Nothing would
/// ever visit those rows again: the derivation walks catalog products only, so
/// no later save rewrites them, and the console cannot resolve their product.
/// This boot-time sweep is the repair: a role of a catalog-absent product is
/// deleted with the same holder semantics as the delete path
/// ([`delete_role_rows`]), while a role of a known product — or a product-less
/// role — is left alone.
///
/// Idempotent: a repaired deployment has no orphan left, so the next run deletes
/// nothing. Returns the number of deleted roles.
pub async fn delete_orphan_product_roles(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    products: &ProductCatalog,
) -> Result<usize, String> {
    let mut deleted = 0;
    for role in catalog.list_all_roles().await? {
        let Some(product_id) = role.product_id.as_deref() else {
            continue;
        };
        if products.get(product_id).is_some() {
            continue;
        }
        delete_role_rows(catalog, users, inv, &role).await?;
        deleted += 1;
    }
    Ok(deleted)
}

/// Delete one role row in its own identity domain, stripping it from its holders
/// and re-materializing their authorization **before** the row is gone.
///
/// The one deletion semantics every role-cascade path shares (product delete,
/// boot orphan sweep): a tenant row goes through [`delete_role_with_holders`], a
/// deployment row strips the platform memberships first
/// ([`resync_platform_role_holders_after_removal`]) and deletes second. No
/// membership keeps an id pointing at a missing role and no session keeps its
/// grants either way.
pub async fn delete_role_rows(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    role: &RoleRecord,
) -> Result<(), String> {
    match role.tenant_id.as_deref() {
        Some(tenant_id) => {
            delete_role_with_holders(catalog, users, inv, tenant_id, &role.id).await
        }
        None => {
            resync_platform_role_holders_after_removal(catalog, users, inv, &role.id).await?;
            catalog.delete_platform_role(role.id.clone()).await
        }
    }
}

/// Products whose roles the actor holds in `tenant` (or the deployment domain
/// when `None`).
///
/// The product entry of design §7 before any caller policy: the union of
/// `product_id` over the roles one membership actually lists, inside one
/// identity domain. Exactly two catalog reads per call:
///
/// - **tenant**: `get_membership(user_id, tenant)`, then `list_roles(tenant)`;
/// - **deployment** (`None`): the user's `list_platform_memberships()` row,
///   then `list_platform_roles()`.
///
/// A missing membership, a non-`Active` membership, and a blank tenant id all
/// yield the empty set — a blank id never falls back to the deployment domain —
/// and the role read is skipped when no membership lists roles. A role grants
/// its product only when the membership lists it **and** it is `Active` (the
/// same predicate the menu tree read applies to held roles): a disabled role
/// contributes nothing, and an id from another domain never matches the
/// domain's role set (fail closed).
///
/// A role without `product_id` contributes nothing: a product license is a
/// role's product, never a wildcard. System roles do contribute (`product_id`
/// is their product). The tenant assignment
/// intersection and the super-admin catalog expansion are caller policy, not
/// part of this resolver.
pub async fn role_product_ids(
    catalog: &dyn CatalogStore,
    user_id: &str,
    tenant: Option<&str>,
) -> Result<BTreeSet<String>, String> {
    let held_role_ids: BTreeSet<String> = match tenant {
        Some(tenant) => {
            let tenant = tenant.trim();
            if tenant.is_empty() {
                return Ok(BTreeSet::new());
            }
            match catalog
                .get_membership(user_id.to_string(), tenant.to_string())
                .await?
            {
                Some(membership) if membership.status == MembershipStatus::Active => {
                    membership.role_ids.into_iter().collect()
                }
                _ => return Ok(BTreeSet::new()),
            }
        }
        None => {
            let membership = catalog
                .list_platform_memberships()
                .await?
                .into_iter()
                .find(|row| row.user_id == user_id);
            match membership {
                Some(membership) if membership.status == MembershipStatus::Active => {
                    membership.role_ids.into_iter().collect()
                }
                _ => return Ok(BTreeSet::new()),
            }
        }
    };
    let roles = match tenant.map(str::trim) {
        Some(tenant) => catalog.list_roles(tenant.to_string()).await?,
        None => catalog.list_platform_roles().await?,
    };
    Ok(roles
        .into_iter()
        .filter(|role| role.status == RoleStatus::Active && held_role_ids.contains(&role.id))
        .filter_map(|role| role.product_id)
        .collect())
}

/// Menus a maintenance backfill may write onto an **empty deployment business**
/// role (`MenusSeeder` → [`CatalogStore::grant_all_enabled_menus_to_empty_roles`]).
///
/// Returns `None` when the row must not be touched:
/// - wrong scope, already has grants, or `system` (system roles belong to
///   [`sync_product_system_roles`]);
/// - missing / blank `product_id`, or the product row is absent;
/// - `menu_mode = All` — that ceiling needs an [`AppCatalog`] and is owned by
///   product sync, never by a blanket "every enabled menu" write.
///
/// Explicit products get [`Product::expanded_menu_ids`] (subtree + ancestors),
/// restricted to ids that still exist. Buttons stay in the ceiling (same as
/// [`product_menus`]).
pub fn maintenance_menus_for_empty_deployment_role(
    role: &RoleRecord,
    product: Option<&Product>,
    menus: &[MenuRecord],
) -> Option<Vec<String>> {
    if role.scope != RoleScope::Deployment || role.system || !role.menu_ids.is_empty() {
        return None;
    }
    let product_id = role.product_id.as_deref()?.trim();
    if product_id.is_empty() {
        return None;
    }
    let product = product.filter(|row| row.id == product_id)?;
    if product.menu_mode != ProductMenuMode::Explicit {
        return None;
    }
    let by_id: HashMap<String, MenuRecord> = menus
        .iter()
        .map(|menu| (menu.id.clone(), menu.clone()))
        .collect();
    let ids: BTreeSet<String> = product
        .expanded_menu_ids(&by_id)
        .into_iter()
        .filter(|id| by_id.contains_key(id))
        .collect();
    Some(ids.into_iter().collect())
}

/// Store a derived system role over `previous` (if any) and report whether the
/// row was written.
async fn store_derived_role(
    catalog: &dyn CatalogStore,
    mut role: RoleRecord,
    previous: Option<&RoleRecord>,
) -> Result<bool, String> {
    if let Some(previous) = previous {
        role.created_at = previous.created_at;
        if unchanged(previous, &role) {
            return Ok(false);
        }
    }
    catalog.save_role(role).await?;
    Ok(true)
}

/// Same row apart from the `updated_at` stamp the caller just derived?
fn unchanged(previous: &RoleRecord, next: &RoleRecord) -> bool {
    let mut next = next.clone();
    next.updated_at = previous.updated_at;
    next == *previous
}
