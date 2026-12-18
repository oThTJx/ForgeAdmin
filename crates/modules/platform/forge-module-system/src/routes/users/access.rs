//! Product access report of one user, derived from tenant product assignment
//! plus the user's effective tenant role grants (`can_enter`, design §4.1).

use super::*;
use crate::catalog::RoleRecord;
use crate::product_catalog::{ProductCatalog, SharedProductRegistry};
use crate::role_model::RoleStatus;
use std::collections::{BTreeMap, BTreeSet};

async fn membership_products(
    catalog: &dyn crate::catalog::CatalogStore,
    snapshot: &ProductCatalog,
    user_id: &str,
    memberships: &[UserTenantMembership],
) -> Result<(BTreeSet<String>, BTreeSet<String>), String> {
    let mut products = BTreeSet::new();
    let mut unresolved = BTreeSet::new();
    let menus = catalog.list_menus().await?;
    let mut tenants: BTreeMap<String, Vec<RoleRecord>> = BTreeMap::new();
    for membership in memberships
        .iter()
        .filter(|row| row.status == MembershipStatus::Active)
    {
        if membership.scope != RoleScope::Tenant {
            continue;
        }
        let Some(tenant) = membership
            .tenant_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        else {
            unresolved.extend(membership.role_ids.iter().cloned());
            continue;
        };
        if !tenants.contains_key(tenant) {
            tenants.insert(
                tenant.to_string(),
                catalog.list_roles(tenant.to_string()).await?,
            );
        }
        let roles = &tenants[tenant];
        let by_id: BTreeMap<&str, &RoleRecord> =
            roles.iter().map(|role| (role.id.as_str(), role)).collect();
        let held: BTreeSet<&str> = membership.role_ids.iter().map(String::as_str).collect();
        let mut raw = Vec::new();
        for role_id in &membership.role_ids {
            match by_id.get(role_id.as_str()) {
                Some(role) if role.status == RoleStatus::Active => {
                    if held.contains(role_id.as_str()) {
                        raw.extend(role.menu_ids.iter().cloned());
                    }
                }
                Some(_) => {}
                None => {
                    unresolved.insert(role_id.clone());
                }
            }
        }
        let is_owner = held.contains(crate::owner::owner_role_id(tenant).as_str());
        let assigned = catalog.list_tenant_products(tenant.to_string()).await?;
        for product_id in assigned {
            let Some(product) = snapshot.get(&product_id) else {
                products.insert(product_id);
                continue;
            };
            if crate::tenant_rbac::can_enter(
                &raw,
                is_owner,
                &product.capability_menu_ids,
                &menus,
            ) {
                products.insert(product_id);
            }
        }
    }
    // A user's Owner/role authority only depends on roles already held; user_id
    // is kept for the future data-scope report extension.
    let _ = user_id;
    Ok((products, unresolved))
}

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
    let access = actor_access(&user, &scope)?;
    if !user_visible_in_access(catalog.as_ref(), access.as_ref(), &account, Some(&user)).await? {
        return Err(WebError::NotFound);
    }
    let memberships = catalog
        .list_memberships_for_user(id.clone())
        .await
        .map_err(WebError::Internal)?;
    let snapshot = products.snapshot();
    let (product_ids, unresolved) = membership_products(
        catalog.as_ref(),
        snapshot.as_ref(),
        &id,
        &memberships,
    )
    .await
    .map_err(WebError::Internal)?;
    let rows = product_rows(snapshot.as_ref(), &product_ids);
    Ok(Json(json!({
        "data": {
            "products": rows,
            "unresolved_role_ids": unresolved.into_iter().collect::<Vec<_>>(),
        }
    })))
}
