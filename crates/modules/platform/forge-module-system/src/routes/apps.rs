//! Session product binding: login candidates, the picker and the bound product.
//!
//! Entry resolution runs against the **session tenant binding** (ADR-031), never
//! a request header: the platform root sees the whole catalog, a member sees the
//! products of the roles its membership lists, capped by the tenant's product
//! assignment. The session scope is the product
//! (`POST /admin/session/product`).

use super::{SharedCatalog, SharedSessions};
use crate::tenant::is_super_admin;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use forge_auth::{
    new_session_id, set_session_cookie, unix_now, CurrentUser, SessionRecord, TenantBinding,
    UserAccount,
};
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// Machine code: the session holds no product binding — the client must pick one.
pub const PRODUCT_SELECTION_REQUIRED: &str = "product_selection_required";
/// Machine code: the bound product's applications do not cover this route.
pub const PRODUCT_SCOPE_DENIED: &str = "product_scope_denied";
/// Machine code: no product candidate — the account may not enter any product.
pub const NO_PRODUCT_GRANTED: &str = "no_product_granted";

fn json_response_with_cookie(
    value: &Value,
    cookie: http::HeaderValue,
) -> Result<Response, WebError> {
    let mut headers = http::HeaderMap::new();
    headers.insert(http::header::SET_COOKIE, cookie);
    Ok((http::StatusCode::OK, headers, axum::Json(value.clone())).into_response())
}

/// Session product scope resolved at login: one product binds directly,
/// several go to the picker, none means the account has nothing to enter.
#[derive(Debug)]
pub(super) struct ProductBinding {
    pub product_id: Option<String>,
    pub products: Vec<Value>,
    pub selection_required: bool,
}

fn product_summary(product: &crate::product_catalog::Product) -> Value {
    json!({
        "id": product.id,
        "title": product.title,
        "title_i18n": product.title_i18n,
        "icon": product.icon,
        "sort": product.sort,
        "home_path": product.home_path,
        "apps": product.apps,
    })
}

/// Candidate products of the session, derived from the roles the actor's
/// membership actually lists (design §9.2).
///
/// - `is_super_admin`: the whole catalog — the single root exception. No role is
///   read, and the tenant product assignment does not cap it.
/// - otherwise: [`role_product_ids`](crate::role_product::role_product_ids) ∩
///   catalog. A tenant binding additionally ∩
///   [`CatalogStore::list_tenant_products`] — a role of a product the tenant is
///   not assigned grants nothing. Both tenant-owned reads run under the session
///   tenant context so Postgres RLS sees the tenant.
///
/// Candidates are ordered by `sort`, then `id`; one binds directly, several go
/// to the picker, zero is `no_product_granted` — login fails closed. Binding
/// grants nothing; it only narrows the view.
pub(super) async fn resolve_login_product_binding(
    catalog: &dyn crate::catalog::CatalogStore,
    products: &crate::product_catalog::ProductCatalog,
    user: &UserAccount,
    binding: &TenantBinding,
) -> Result<ProductBinding, WebError> {
    // TODO(T23): the empty-catalog fallback (single-tenant deployments shipped
    // without a product catalog) is owned by T23, which removes this branch
    // together with the remaining application scope. Kept here so T13 does not
    // overlap R5.
    if products.entries().is_empty() {
        return Ok(ProductBinding {
            product_id: None,
            products: Vec::new(),
            selection_required: false,
        });
    }
    let allowed: Option<BTreeSet<String>> = if is_super_admin(user) {
        None
    } else {
        Some(match binding {
            TenantBinding::Global => crate::role_product::role_product_ids(catalog, &user.id, None)
                .await
                .map_err(WebError::Internal)?,
            TenantBinding::Tenant { tenant_id } => {
                let context = forge_kernel::core::TenantId::new(tenant_id.clone())
                    .map(forge_kernel::core::TenantContext::Tenant)
                    .map_err(|error| WebError::BadRequest(format!("invalid tenant: {error}")))?;
                forge_kernel::core::with_tenant(context, async {
                    let roles = crate::role_product::role_product_ids(
                        catalog,
                        &user.id,
                        Some(tenant_id.as_str()),
                    )
                    .await?;
                    let assigned: BTreeSet<String> = catalog
                        .list_tenant_products(tenant_id.clone())
                        .await?
                        .into_iter()
                        .collect();
                    Ok::<BTreeSet<String>, String>(roles.intersection(&assigned).cloned().collect())
                })
                .await
                .map_err(WebError::Internal)?
            }
        })
    };
    let mut candidates: Vec<crate::product_catalog::Product> = products
        .entries()
        .iter()
        .filter(|product| {
            allowed
                .as_ref()
                .is_none_or(|allowed| allowed.contains(&product.id))
        })
        .cloned()
        .collect();
    candidates.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
    if candidates.is_empty() {
        return Err(WebError::Forbidden(NO_PRODUCT_GRANTED.into()));
    }
    let selection_required = candidates.len() > 1;
    Ok(ProductBinding {
        product_id: if selection_required {
            None
        } else {
            Some(candidates[0].id.clone())
        },
        products: candidates.iter().map(product_summary).collect(),
        selection_required,
    })
}

#[derive(Deserialize)]
pub(super) struct BindProductIn {
    product_id: String,
}

/// `POST /admin/session/product` — bind (and rotate) the session's product.
pub(super) async fn bind_session_product(
    user: CurrentUser,
    headers: http::HeaderMap,
    State(catalog): State<SharedCatalog>,
    State(products): State<crate::SharedProductRegistry>,
    State(sessions): State<SharedSessions>,
    State(cookie): State<super::SecureSessionCookie>,
    Json(input): Json<BindProductIn>,
) -> Result<Response, WebError> {
    super::auth::require_same_origin(&headers)?;
    products
        .ensure_fresh(std::time::Duration::from_secs(5))
        .await
        .map_err(WebError::Internal)?;
    let product_catalog = products.snapshot();
    let binding = match &user.tenant {
        TenantBinding::Global => TenantBinding::Global,
        TenantBinding::Tenant { tenant_id } => TenantBinding::tenant(tenant_id.as_str()),
    };
    let outcome = resolve_login_product_binding(
        catalog.as_ref(),
        product_catalog.as_ref(),
        &user.user,
        &binding,
    )
    .await?;
    let product_id = input.product_id.trim().to_string();
    let Some(card) = outcome
        .products
        .iter()
        .find(|card| card.get("id").and_then(Value::as_str) == Some(product_id.as_str()))
    else {
        return Err(WebError::Forbidden("product_not_granted".into()));
    };
    let home_path = card.get("home_path").cloned();

    let current = sessions
        .get(&user.session_id)
        .await
        .map_err(WebError::from)?
        .ok_or_else(|| WebError::Unauthorized("session missing".into()))?;
    let now = unix_now();
    let new_id = new_session_id();
    let rotated = SessionRecord {
        session_id: new_id.clone(),
        user_id: current.user_id,
        permissions: user.user.permissions.clone(),
        perm_version: user.user.perm_version,
        entry_id: current.entry_id,
        created_at_unix: now,
        expires_at_unix: current.expires_at_unix,
        tenant: current.tenant.clone(),
        product_id: Some(product_id.clone()),
    };
    sessions.create(rotated).await.map_err(WebError::from)?;
    sessions
        .delete(&user.session_id)
        .await
        .map_err(WebError::from)?;
    let max_age = current
        .expires_at_unix
        .map(|exp| exp.saturating_sub(now))
        .unwrap_or(60 * 60 * 12);
    json_response_with_cookie(
        &json!({
            "ok": true,
            "product_id": product_id,
            "home_path": home_path,
            "expires_at": current.expires_at_unix,
        }),
        set_session_cookie(&new_id, max_age, cookie.0),
    )
}

/// `GET /admin/products/mine` — products this session may enter.
pub(super) async fn list_my_products(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(products): State<crate::SharedProductRegistry>,
) -> Result<Json<Value>, WebError> {
    products
        .ensure_fresh(std::time::Duration::from_secs(5))
        .await
        .map_err(WebError::Internal)?;
    let product_catalog = products.snapshot();
    let binding = match &user.tenant {
        TenantBinding::Global => TenantBinding::Global,
        TenantBinding::Tenant { tenant_id } => TenantBinding::tenant(tenant_id.as_str()),
    };
    let items = match resolve_login_product_binding(
        catalog.as_ref(),
        product_catalog.as_ref(),
        &user.user,
        &binding,
    )
    .await
    {
        Ok(outcome) => outcome.products,
        Err(WebError::Forbidden(_)) => Vec::new(),
        Err(error) => return Err(error),
    };
    Ok(Json(json!({
        "data": items,
        "product_id": user.product_id,
        "product_selection_required": user.product_id.is_none() && !items.is_empty(),
    })))
}

#[cfg(test)]
mod tests {
    use crate::app_catalog::AppCatalog;
    use forge_admin_runtime::i18n_map;
    use forge_auth::{UserAccount, UserStatus};
    use forge_kernel::core::AttrMap;
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};

    fn account(id: &str, platform: bool) -> UserAccount {
        UserAccount {
            id: id.into(),
            username: id.into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: vec![],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_super_admin: platform,
        }
    }

    fn surface(title: &str, home: &str, sort: i32) -> forge_admin_runtime::ApplicationSurface {
        forge_admin_runtime::ApplicationSurface {
            title: title.into(),
            title_i18n: i18n_map(title, title),
            icon: None,
            sort,
            home_path: home.into(),
        includes: forge_admin_runtime::ShellIncludes::default(),
        }
    }

    fn product_apps() -> AppCatalog {
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
        ];
        let surfaces = vec![
            ("forge.module.system".into(), surface("platform", "/dashboard", 900)),
            ("forge.module.mall".into(), surface("mall", "/biz/mall", 10)),
            ("forge.module.cms".into(), surface("cms", "/content/cms", 20)),
        ];
        AppCatalog::build(&descriptors, &surfaces).expect("catalog")
    }

    fn two_products(apps: &AppCatalog) -> crate::product_catalog::ProductCatalog {
        crate::product_catalog::ProductCatalog::build(
            vec![
                crate::product_catalog::Product {
                    id: "commerce".into(),
                    title: "Commerce".into(),
                    apps: vec!["forge.app.mall".into()],
                    home_path: "/biz/mall".into(),
                    ..Default::default()
                },
                crate::product_catalog::Product {
                    id: "content".into(),
                    title: "Content".into(),
                    apps: vec!["forge.app.cms".into()],
                    home_path: "/content/cms".into(),
                    ..Default::default()
                },
            ],
            apps,
        )
        .expect("products")
    }

    /// Product entry resolution (design §9.2): login candidates are the catalog
    /// products of the roles the actor's membership actually lists, capped by
    /// the tenant's product assignment.
    mod product_binding {
        use super::super::{resolve_login_product_binding, ProductBinding, NO_PRODUCT_GRANTED};
        use super::{account, product_apps, two_products};
        use crate::app_catalog::AppCatalog;
        use crate::catalog::{
            active_membership, MembershipStatus, MembershipStore, MemoryCatalog, RoleRecord,
            RoleScope, RoleStore, TenantRecord, TenantStatus, TenantStore, UserTenantMembership,
        };
        use crate::product_catalog::{Product, ProductCatalog};
        use forge_auth::TenantBinding;
        use forge_web_axum::WebError;

        fn tenant_role(id: &str, tenant: &str, product: Option<&str>) -> RoleRecord {
            RoleRecord {
                id: id.into(),
                scope: RoleScope::Tenant,
                tenant_id: Some(tenant.into()),
                product_id: product.map(str::to_string),
                name: id.into(),
                ..Default::default()
            }
        }

        fn deployment_role(id: &str, product: &str) -> RoleRecord {
            RoleRecord {
                id: id.into(),
                scope: RoleScope::Deployment,
                product_id: Some(product.into()),
                system: true,
                name: id.into(),
                ..Default::default()
            }
        }

        async fn store_role(memory: &MemoryCatalog, role: RoleRecord) {
            memory.save_role(role).await.unwrap();
        }

        async fn assign_products(memory: &MemoryCatalog, tenant: &str, products: &[&str]) {
            memory
                .update_tenant_with_products(
                    TenantRecord {
                        id: tenant.into(),
                        name: tenant.into(),
                        status: TenantStatus::Active,
                        description: None,
                        created_at: 0,
                        updated_at: 0,
                    },
                    products.iter().map(|product| product.to_string()).collect(),
                )
                .await
                .unwrap();
        }

        async fn hold(memory: &MemoryCatalog, user: &str, tenant: &str, role_ids: &[&str]) {
            memory
                .save_membership(active_membership(
                    user,
                    tenant,
                    role_ids.iter().map(|id| id.to_string()).collect(),
                    None,
                ))
                .await
                .unwrap();
        }

        fn ids(binding: &ProductBinding) -> Vec<String> {
            binding
                .products
                .iter()
                .filter_map(|card| card["id"].as_str().map(str::to_string))
                .collect()
        }

        /// Two products whose `sort` order is the reverse of their id order, so
        /// the assertion below proves the ordering key.
        fn sorted_products(apps: &AppCatalog) -> ProductCatalog {
            ProductCatalog::build(
                vec![
                    Product {
                        id: "commerce".into(),
                        title: "Commerce".into(),
                        apps: vec!["forge.app.mall".into()],
                        sort: 20,
                        ..Default::default()
                    },
                    Product {
                        id: "content".into(),
                        title: "Content".into(),
                        apps: vec!["forge.app.cms".into()],
                        sort: 10,
                        ..Default::default()
                    },
                ],
                apps,
            )
            .expect("products")
        }

        #[tokio::test]
        async fn product_binding_single_role_candidate_binds_directly() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            assign_products(&memory, "t1", &["commerce"]).await;
            store_role(&memory, tenant_role("t1-commerce", "t1", Some("commerce"))).await;
            hold(&memory, "u1", "t1", &["t1-commerce"]).await;

            let binding = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("u1", false),
                &TenantBinding::tenant("t1"),
            )
            .await
            .unwrap();
            assert_eq!(binding.product_id.as_deref(), Some("commerce"));
            assert!(!binding.selection_required);
            assert_eq!(binding.products.len(), 1);
            assert_eq!(binding.products[0]["home_path"], "/biz/mall");
        }

        #[tokio::test]
        async fn product_binding_several_role_products_require_selection() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            assign_products(&memory, "t1", &["commerce", "content"]).await;
            store_role(&memory, tenant_role("t1-commerce", "t1", Some("commerce"))).await;
            store_role(&memory, tenant_role("t1-content", "t1", Some("content"))).await;
            hold(&memory, "u1", "t1", &["t1-commerce", "t1-content"]).await;

            let binding = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("u1", false),
                &TenantBinding::tenant("t1"),
            )
            .await
            .unwrap();
            assert!(binding.product_id.is_none());
            assert!(binding.selection_required);
            assert_eq!(ids(&binding), vec!["commerce", "content"]);
        }

        /// The one root exception: the platform root enters every catalog
        /// product, ordered by `sort` then `id`, without any role or tenant
        /// assignment read.
        #[tokio::test]
        async fn super_admin_sees_all_catalog_products_without_roles() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            // A tenant cap that would empty a role-derived set must not apply.
            assign_products(&memory, "t1", &["commerce"]).await;

            let binding = resolve_login_product_binding(
                &memory,
                &sorted_products(&apps),
                &account("root", true),
                &TenantBinding::tenant("t1"),
            )
            .await
            .unwrap();
            assert!(binding.product_id.is_none());
            assert!(binding.selection_required);
            assert_eq!(ids(&binding), vec!["content", "commerce"]);
        }

        /// A role of a product the tenant is not assigned grants no entry.
        #[tokio::test]
        async fn tenant_products_cap_the_role_products() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            assign_products(&memory, "t1", &["content"]).await;
            store_role(&memory, tenant_role("t1-commerce", "t1", Some("commerce"))).await;
            hold(&memory, "u1", "t1", &["t1-commerce"]).await;

            let err = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("u1", false),
                &TenantBinding::tenant("t1"),
            )
            .await
            .unwrap_err();
            assert!(
                matches!(&err, WebError::Forbidden(code) if code == NO_PRODUCT_GRANTED),
                "{err:?}"
            );
        }

        /// A builtin / product-less role (and a role naming a product outside the
        /// catalog) yields no entry: a wildcard is not a product license.
        #[tokio::test]
        async fn role_without_product_grants_no_entry() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            assign_products(&memory, "t1", &["commerce", "content"]).await;
            store_role(
                &memory,
                RoleRecord {
                    builtin: true,
                    ..tenant_role("builtin", "t1", None)
                },
            )
            .await;
            store_role(&memory, tenant_role("t1-legacy", "t1", None)).await;
            store_role(&memory, tenant_role("t1-ghost", "t1", Some("retired"))).await;
            hold(&memory, "u1", "t1", &["builtin", "t1-legacy", "t1-ghost"]).await;

            let err = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("u1", false),
                &TenantBinding::tenant("t1"),
            )
            .await
            .unwrap_err();
            assert!(
                matches!(&err, WebError::Forbidden(code) if code == NO_PRODUCT_GRANTED),
                "{err:?}"
            );
        }

        /// Deployment domain: the platform membership's deployment roles decide;
        /// no membership at all fails closed.
        #[tokio::test]
        async fn product_binding_deployment_domain_uses_platform_roles() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            store_role(&memory, deployment_role("sys:commerce", "commerce")).await;
            memory
                .save_membership(UserTenantMembership {
                    user_id: "u1".into(),
                    scope: RoleScope::Deployment,
                    tenant_id: None,
                    role_ids: vec!["sys:commerce".into()],
                    status: MembershipStatus::Active,
                    ..Default::default()
                })
                .await
                .unwrap();

            let binding = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("u1", false),
                &TenantBinding::Global,
            )
            .await
            .unwrap();
            assert_eq!(binding.product_id.as_deref(), Some("commerce"));

            let err = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("nobody", false),
                &TenantBinding::Global,
            )
            .await
            .unwrap_err();
            assert!(
                matches!(&err, WebError::Forbidden(code) if code == NO_PRODUCT_GRANTED),
                "{err:?}"
            );
        }

        /// The empty catalog branch (T23 owns its removal) still defers to the
        /// legacy application scope instead of rejecting the login.
        #[tokio::test]
        async fn empty_catalog_defers_to_the_legacy_scope() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            let binding = resolve_login_product_binding(
                &memory,
                &crate::product_catalog::ProductCatalog::build(vec![], &apps).unwrap(),
                &account("u1", false),
                &TenantBinding::tenant("t1"),
            )
            .await
            .unwrap();
            assert!(binding.product_id.is_none());
            assert!(binding.products.is_empty());
            assert!(!binding.selection_required);
        }
    }
}
