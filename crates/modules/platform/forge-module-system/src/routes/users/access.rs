//! Product access report of one user, resolved from its memberships.
//!
//! The console cannot derive this: a deployment-wide session reads deployment
//! roles while the users list carries tenant users whose `role_ids` are that
//! tenant's roles. The server reads one membership list and resolves every role
//! id in its **own** identity domain.

use super::*;
use crate::catalog::RoleRecord;
use crate::product_catalog::{ProductCatalog, SharedProductRegistry};
use crate::role_model::RoleStatus;
use std::collections::{BTreeMap, BTreeSet};

/// Resolve one domain's granted role ids against that domain's role rows.
///
/// A role contributes its product only when it is `Active` and carries one; a
/// known but disabled row grants nothing. An id the domain does not list is
/// `unresolved` — broken data the report states instead of hiding.
fn collect_domain_products(
    roles: &[RoleRecord],
    role_ids: &[String],
    products: &mut BTreeSet<String>,
    unresolved: &mut BTreeSet<String>,
) {
    let by_id: BTreeMap<&str, &RoleRecord> =
        roles.iter().map(|role| (role.id.as_str(), role)).collect();
    for role_id in role_ids {
        match by_id.get(role_id.as_str()) {
            Some(role) if role.status == RoleStatus::Active => {
                if let Some(product_id) = role
                    .product_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                {
                    products.insert(product_id.to_string());
                }
            }
            Some(_) => {}
            None => {
                unresolved.insert(role_id.clone());
            }
        }
    }
}

/// Products granted by the **Active** memberships of one user.
///
/// One role read per distinct identity domain — deployment roles once, tenant
/// roles once per tenant a membership names — never one read per role.
async fn membership_products(
    catalog: &dyn crate::catalog::CatalogStore,
    memberships: &[UserTenantMembership],
) -> Result<(BTreeSet<String>, BTreeSet<String>), String> {
    let mut products = BTreeSet::new();
    let mut unresolved = BTreeSet::new();
    let mut platform: Option<Vec<RoleRecord>> = None;
    let mut tenants: BTreeMap<String, Vec<RoleRecord>> = BTreeMap::new();
    for membership in memberships
        .iter()
        .filter(|row| row.status == MembershipStatus::Active)
    {
        match membership.scope {
            RoleScope::Deployment => {
                if platform.is_none() {
                    platform = Some(catalog.list_platform_roles().await?);
                }
                collect_domain_products(
                    platform.as_deref().unwrap_or_default(),
                    &membership.role_ids,
                    &mut products,
                    &mut unresolved,
                );
            }
            RoleScope::Tenant => {
                let Some(tenant) = membership
                    .tenant_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                else {
                    // A tenant membership without a tenant names no domain to
                    // resolve against: its ids stay unresolved (broken row).
                    unresolved.extend(membership.role_ids.iter().cloned());
                    continue;
                };
                if !tenants.contains_key(tenant) {
                    tenants.insert(
                        tenant.to_string(),
                        catalog.list_roles(tenant.to_string()).await?,
                    );
                }
                collect_domain_products(
                    &tenants[tenant],
                    &membership.role_ids,
                    &mut products,
                    &mut unresolved,
                );
            }
        }
    }
    Ok((products, unresolved))
}

/// Report rows for `product_ids`, in catalog order.
///
/// A role may still point at a deleted product: the id becomes the title
/// (`unknown`), so a dangling grant stays visible instead of vanishing.
fn product_rows(snapshot: &ProductCatalog, product_ids: &BTreeSet<String>) -> Vec<Value> {
    let mut rows = Vec::new();
    for product in snapshot.entries() {
        if product_ids.contains(product.id.as_str()) {
            rows.push(json!({
                "id": product.id,
                "title": product.title,
                "title_i18n": product.title_i18n,
            }));
        }
    }
    for id in product_ids {
        if snapshot.get(id).is_none() {
            rows.push(json!({
                "id": id,
                "title": id,
                "title_i18n": {},
                "unknown": true,
            }));
        }
    }
    rows
}

/// Read-only product access report: which products the user's memberships
/// grant, with the titles of the product catalog snapshot.
///
/// Scope follows the users surface: a deployment-wide caller inspects any
/// account, a tenant-domain caller only a member of its own tenant (a foreign
/// member is `NotFound`, indistinguishable from an unknown id).
pub(crate) async fn product_access(
    user: CurrentUser,
    Path(id): Path<String>,
    State(users): State<SharedUsers>,
    State(catalog): State<SharedCatalog>,
    State(products): State<SharedProductRegistry>,
    State(scope): State<SharedTenantScope>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.access")?;
    let account = users
        .find_by_id(&id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    // Tenant isolation before any role read: a cross-tenant target is missing.
    let access = actor_access(&user, &scope)?;
    if !user_visible_in_access(catalog.as_ref(), access.as_ref(), &account).await? {
        return Err(WebError::NotFound);
    }
    let memberships = catalog
        .list_memberships_for_user(id)
        .await
        .map_err(WebError::Internal)?;
    let (product_ids, unresolved) = membership_products(catalog.as_ref(), &memberships)
        .await
        .map_err(WebError::Internal)?;
    let rows = product_rows(&products.snapshot(), &product_ids);
    Ok(Json(json!({
        "data": {
            "products": rows,
            "unresolved_role_ids": unresolved.into_iter().collect::<Vec<_>>(),
        }
    })))
}
