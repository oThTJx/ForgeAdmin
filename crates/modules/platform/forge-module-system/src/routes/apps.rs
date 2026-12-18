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
use std::collections::BTreeMap;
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
    /// Soft auto-bind hint for callers that still opt in; login/MFA ignore it.
    #[allow(dead_code)]
    pub product_id: Option<String>,
    pub products: Vec<Value>,
    #[allow(dead_code)]
    pub selection_required: bool,
}

fn product_summary(
    product: &crate::product_catalog::Product,
    tenant_product_id: Option<&str>,
) -> Value {
    json!({
        "id": product.id,
        "tenant_product_id": tenant_product_id,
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
/// - otherwise: the tenant's assigned products filtered by `can_enter`
///   (role menu grants ∩ the product's capability menu ceiling). Both
///   tenant-owned reads run under the session tenant context so Postgres RLS
///   sees the tenant.
///
/// Candidates are ordered by `sort`, then `id`; one binds directly, several go
/// to the picker, zero is `no_product_granted` — login fails closed. There is no
/// empty-catalog fallback: boot validation requires a non-empty catalog, and an
/// empty snapshot yields zero candidates like any other ungranted account.
/// Binding grants nothing; it only narrows the view.
pub(super) async fn resolve_login_product_binding(
    catalog: &dyn crate::catalog::CatalogStore,
    products: &crate::product_catalog::ProductCatalog,
    user: &UserAccount,
    binding: &TenantBinding,
) -> Result<ProductBinding, WebError> {
    let mut instances: BTreeMap<String, String> = BTreeMap::new();
    let allowed: Option<BTreeSet<String>> = if is_super_admin(user) {
        None
    } else {
        Some(match binding {
            TenantBinding::Global => BTreeSet::new(),
            TenantBinding::Tenant { tenant_id } => {
                let context = forge_kernel::core::TenantId::new(tenant_id.clone())
                    .map(forge_kernel::core::TenantContext::Tenant)
                    .map_err(|error| WebError::BadRequest(format!("invalid tenant: {error}")))?;
                let (allowed, active_instances) = forge_kernel::core::with_tenant(context, async {
                    let assigned = catalog.list_tenant_products(tenant_id.clone()).await?;
                    let membership = catalog
                        .get_membership(user.id.clone(), tenant_id.clone())
                        .await?;
                    let Some(m) = membership.filter(|m| {
                        m.status == crate::catalog::MembershipStatus::Active
                    }) else {
                        return Ok((BTreeSet::new(), Vec::new()));
                    };
                    let held: BTreeSet<String> = m.role_ids.iter().cloned().collect();
                    let is_owner = held.contains(&crate::owner::owner_role_id(tenant_id.as_str()));
                    let menus = catalog.list_menus().await?;
                    let roles = catalog.list_roles(tenant_id.clone()).await?;
                    let mut raw = Vec::new();
                    for role in roles {
                        if role.status == crate::role_model::RoleStatus::Active
                            && held.contains(&role.id)
                        {
                            raw.extend(role.menu_ids);
                        }
                    }
                    let allowed: BTreeSet<String> = assigned
                        .into_iter()
                        .filter(|product_id| {
                            products.get(product_id).is_some_and(|product| {
                                crate::tenant_rbac::can_enter(
                                    &raw,
                                    is_owner,
                                    &product.capability_menu_ids,
                                    &menus,
                                )
                            })
                        })
                        .collect();
                    let instances = catalog
                        .list_tenant_product_instances(tenant_id.clone())
                        .await?
                        .into_iter()
                        .filter(|row| row.status == crate::catalog::TenantProductStatus::Active)
                        .map(|row| (row.product_id, row.id))
                        .collect::<Vec<_>>();
                    Ok::<(BTreeSet<String>, Vec<(String, String)>), String>((allowed, instances))
                })
                .await
                .map_err(WebError::Internal)?;
                instances = active_instances.into_iter().collect();
                allowed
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
        products: candidates
            .iter()
            .map(|product| {
                product_summary(product, instances.get(&product.id).map(String::as_str))
            })
            .collect(),
        selection_required,
    })
}

#[derive(Deserialize)]
pub(super) struct BindProductIn {
    product_id: String,
}

/// `POST /admin/session/product` — bind (and rotate) into the product shell.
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
        TenantBinding::Global => {
            return Err(WebError::BadRequest(
                "control session cannot bind a product".into(),
            ));
        }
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
        // No can_enter / not granted for this tenant membership.
        return Err(WebError::Forbidden("product_not_granted".into()));
    };
    let home_path = card.get("home_path").cloned();
    let TenantBinding::Tenant { tenant_id } = &user.tenant else {
        return Err(WebError::BadRequest(
            "control session cannot bind a product".into(),
        ));
    };
    let instance = catalog
        .get_tenant_product_instance(tenant_id.clone(), product_id.clone())
        .await
        .map_err(WebError::Internal)?
        .filter(|row| row.status == crate::catalog::TenantProductStatus::Active)
        .ok_or_else(|| WebError::Forbidden("product_not_granted".into()))?;

    let current = sessions
        .get(&user.session_id)
        .await
        .map_err(WebError::from)?
        .ok_or_else(|| WebError::Unauthorized("session missing".into()))?;
    let now = unix_now();
    let new_id = new_session_id();
    let rotated = SessionRecord::build(
        new_id.clone(),
        current.user_id,
        user.user.permissions.clone(),
        user.user.perm_version,
        current.entry_id,
        now,
        current.expires_at_unix,
        current.tenant.clone(),
        Some(product_id.clone()),
    )
    .map_err(WebError::BadRequest)?
    .with_mfa_verified(current.mfa_verified)
    .with_tenant_product_id(instance.id)
    .map_err(WebError::BadRequest)?;
    sessions
        .create(rotated.clone())
        .await
        .map_err(WebError::from)?;
    sessions
        .delete(&user.session_id)
        .await
        .map_err(WebError::from)?;
    let max_age = current
        .expires_at_unix
        .map(|exp| exp.saturating_sub(now))
        .unwrap_or(60 * 60 * 12);
    let mut body = json!({
        "ok": true,
        "home_path": home_path,
        "expires_at": current.expires_at_unix,
        "tenant_binding": match &rotated.tenant {
            TenantBinding::Global => json!({ "kind": "global" }),
            TenantBinding::Tenant { tenant_id } => json!({
                "kind": "tenant",
                "tenant_id": tenant_id,
            }),
        },
        "product_selection_required": false,
    });
    if let Some(obj) = body.as_object_mut() {
        if let Some(shell) = super::auth::session_shell_fields(
            &rotated,
            super::auth::must_change_password(&user.user),
        )
        .as_object()
        {
            for (key, value) in shell {
                obj.insert(key.clone(), value.clone());
            }
        }
    }
    json_response_with_cookie(
        &body,
        set_session_cookie(&new_id, max_age, cookie.0),
    )
}

/// `POST /admin/session/base` — clear product and land on tenant_base (rotate id).
pub(super) async fn clear_session_product(
    user: CurrentUser,
    headers: http::HeaderMap,
    State(sessions): State<SharedSessions>,
    State(cookie): State<super::SecureSessionCookie>,
) -> Result<Response, WebError> {
    super::auth::require_same_origin(&headers)?;
    if matches!(user.tenant, TenantBinding::Global) {
        return Err(WebError::BadRequest(
            "control session has no product shell to leave".into(),
        ));
    }
    let current = sessions
        .get(&user.session_id)
        .await
        .map_err(WebError::from)?
        .ok_or_else(|| WebError::Unauthorized("session missing".into()))?;
    let now = unix_now();
    let new_id = new_session_id();
    let rotated = SessionRecord::build(
        new_id.clone(),
        current.user_id,
        user.user.permissions.clone(),
        user.user.perm_version,
        current.entry_id,
        now,
        current.expires_at_unix,
        current.tenant.clone(),
        None,
    )
    .map_err(WebError::BadRequest)?;
    sessions
        .create(rotated.clone())
        .await
        .map_err(WebError::from)?;
    sessions
        .delete(&user.session_id)
        .await
        .map_err(WebError::from)?;
    let max_age = current
        .expires_at_unix
        .map(|exp| exp.saturating_sub(now))
        .unwrap_or(60 * 60 * 12);
    let mut body = json!({
        "ok": true,
        "expires_at": current.expires_at_unix,
        "tenant_binding": match &rotated.tenant {
            TenantBinding::Global => json!({ "kind": "global" }),
            TenantBinding::Tenant { tenant_id } => json!({
                "kind": "tenant",
                "tenant_id": tenant_id,
            }),
        },
        "product_selection_required": false,
    });
    if let Some(obj) = body.as_object_mut() {
        if let Some(shell) = super::auth::session_shell_fields(
            &rotated,
            super::auth::must_change_password(&user.user),
        )
        .as_object()
        {
            for (key, value) in shell {
                obj.insert(key.clone(), value.clone());
            }
        }
    }
    json_response_with_cookie(
        &body,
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
        // Explicit product switch only; control/tenant_base do not force the picker.
        "product_selection_required": false,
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
                    capability_menu_ids: vec!["biz.mall".into()],
                    ..Default::default()
                },
                crate::product_catalog::Product {
                    id: "content".into(),
                    title: "Content".into(),
                    apps: vec!["forge.app.cms".into()],
                    home_path: "/content/cms".into(),
                    capability_menu_ids: vec!["content.cms".into()],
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
            active_membership, MembershipStatus, MembershipStore, MemoryCatalog, MenuStore,
            RoleRecord, RoleScope, RoleStore, TenantRecord, TenantStatus, TenantStore,
            UserTenantMembership,
        };
        use crate::product_catalog::{Product, ProductCatalog};
        use forge_auth::TenantBinding;
        use forge_web_axum::WebError;

        fn tenant_role(id: &str, tenant: &str, product: Option<&str>) -> RoleRecord {
            let menu_ids = match product {
                Some("commerce") => vec!["biz.mall".to_string()],
                Some("content") => vec!["content.cms".to_string()],
                Some("retired") => vec!["retired.cap".to_string()],
                _ => Vec::new(),
            };
            RoleRecord {
                id: id.into(),
                scope: RoleScope::Tenant,
                tenant_id: Some(tenant.into()),
                name: id.into(),
                menu_ids,
                ..Default::default()
            }
        }

        fn deployment_role(id: &str, _product: &str) -> RoleRecord {
            RoleRecord {
                id: id.into(),
                scope: RoleScope::Deployment,
                system: true,
                name: id.into(),
                ..Default::default()
            }
        }

        async fn store_role(memory: &MemoryCatalog, role: RoleRecord) {
            memory.save_role(role).await.unwrap();
        }

        async fn store_capability_menus(memory: &MemoryCatalog) {
            for id in ["biz.mall", "content.cms"] {
                memory
                    .save_menu(crate::catalog::MenuRecord {
                        id: id.into(),
                        title: id.into(),
                        menu_type: "menu".into(),
                        surface: crate::MenuSurface::Capability,
                        ..Default::default()
                    })
                    .await
                    .unwrap();
            }
        }

        async fn assign_products(memory: &MemoryCatalog, tenant: &str, products: &[&str]) {
            store_capability_menus(memory).await;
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

        /// A product-less role (and a role naming a product outside the catalog)
        /// yields no entry: a product license is the role's product, not a
        /// wildcard.
        #[tokio::test]
        async fn role_without_product_grants_no_entry() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            assign_products(&memory, "t1", &["commerce", "content"]).await;
            store_role(&memory, tenant_role("no-product", "t1", None)).await;
            store_role(&memory, tenant_role("t1-bare", "t1", None)).await;
            store_role(&memory, tenant_role("t1-ghost", "t1", Some("retired"))).await;
            hold(&memory, "u1", "t1", &["no-product", "t1-bare", "t1-ghost"]).await;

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

        /// Global (deployment) identity never binds a product: it lands in the
        /// control shell, so non-super principals get no product candidates.
        #[tokio::test]
        async fn product_binding_global_domain_denies_non_super() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            let err = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("u1", false),
                &TenantBinding::Global,
            )
            .await
            .unwrap_err();
            assert!(
                matches!(&err, WebError::Forbidden(code) if code == NO_PRODUCT_GRANTED),
                "{err:?}"
            );
        }

        /// No fallback: an empty catalog yields zero candidates and the login
        /// fails closed exactly like an ungranted account.
        #[tokio::test]
        async fn empty_catalog_denies_login() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            let err = resolve_login_product_binding(
                &memory,
                &crate::product_catalog::ProductCatalog::build(vec![], &apps).unwrap(),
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
    }

    mod session_shell_switch {
        use super::super::{
            bind_session_product, clear_session_product, BindProductIn,
        };
        use super::{account, product_apps, two_products};
        use crate::catalog::{
            active_membership, MembershipStore, MemoryCatalog, MenuStore, RoleRecord, RoleScope,
            RoleStore, TenantRecord, TenantStatus, TenantStore,
        };
        use crate::product_catalog::ProductRegistry;
        use crate::routes::{SecureSessionCookie, SharedCatalog, SharedSessions};
        use axum::body::to_bytes;
        use axum::extract::State;
        use axum::Json;
        use forge_auth::{
            unix_now, CurrentUser, MemorySessionStore, SessionRecord, TenantBinding,
        };
        use forge_kernel::core::{AttrMap, Identity};
        use forge_web_axum::WebError;
        use http::HeaderMap;
        use std::sync::Arc;

        fn headers_same_origin() -> HeaderMap {
            let mut headers = HeaderMap::new();
            headers.insert(http::header::HOST, "localhost:3020".parse().unwrap());
            headers.insert(
                http::header::ORIGIN,
                "http://localhost:3020".parse().unwrap(),
            );
            headers
        }

        fn tenant_user(session_id: &str) -> CurrentUser {
            CurrentUser {
                session_id: session_id.into(),
                user: account("u1", false),
                identity: Identity {
                    user_id: Some("u1".into()),
                    entry: None,
                    attrs: AttrMap::new(),
                    perm_version: 1,
                },
                tenant: TenantBinding::tenant("t1"),
                product_id: None,
                effective_permissions: None,
            }
        }

        async fn seed_catalog() -> SharedCatalog {
            let memory = MemoryCatalog::new();
            memory
                .save_menu(crate::catalog::MenuRecord {
                    id: "biz.mall".into(),
                    title: "Mall".into(),
                    menu_type: "menu".into(),
                    surface: crate::MenuSurface::Capability,
                    ..Default::default()
                })
                .await
                .unwrap();
            memory
                .update_tenant_with_products(
                    TenantRecord {
                        id: "t1".into(),
                        name: "T1".into(),
                        status: TenantStatus::Active,
                        description: None,
                        created_at: 0,
                        updated_at: 0,
                    },
                    vec!["commerce".into()],
                )
                .await
                .unwrap();
            memory
                .save_role(RoleRecord {
                    id: "r1".into(),
                    scope: RoleScope::Tenant,
                    tenant_id: Some("t1".into()),
                    name: "r1".into(),
                    menu_ids: vec!["biz.mall".into()],
                    ..Default::default()
                })
                .await
                .unwrap();
            memory
                .save_membership(active_membership(
                    "u1",
                    "t1",
                    vec!["r1".into()],
                    None,
                ))
                .await
                .unwrap();
            Arc::new(memory) as SharedCatalog
        }

        #[tokio::test]
        async fn bind_product_rotates_to_product_shell() {
            let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
            sessions
                .create(
                    SessionRecord::build(
                        "s1",
                        "u1",
                        vec![],
                        1,
                        Some("admin".into()),
                        unix_now(),
                        Some(unix_now() + 3600),
                        TenantBinding::tenant("t1"),
                        None,
                    )
                    .unwrap(),
                )
                .await
                .unwrap();
            let products = Arc::new(ProductRegistry::from_catalog(two_products(&product_apps())));
            let resp = bind_session_product(
                tenant_user("s1"),
                headers_same_origin(),
                State(seed_catalog().await),
                State(products),
                State(sessions.clone()),
                State(SecureSessionCookie(false)),
                Json(BindProductIn {
                    product_id: "commerce".into(),
                }),
            )
            .await
            .expect("bind");
            let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["scope"], "product");
            assert_eq!(body["product_id"], "commerce");
            assert_eq!(body["identity_domain"], "tenant");
            assert!(sessions.get("s1").await.unwrap().is_none());
            let list = sessions.list_sessions().await.unwrap();
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].scope.as_str(), "product");
            assert_eq!(list[0].product_id.as_deref(), Some("commerce"));
        }

        #[tokio::test]
        async fn clear_product_returns_tenant_base_and_rotates_id() {
            let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
            sessions
                .create(
                    SessionRecord::build(
                        "s1",
                        "u1",
                        vec![],
                        1,
                        Some("admin".into()),
                        unix_now(),
                        Some(unix_now() + 3600),
                        TenantBinding::tenant("t1"),
                        Some("commerce".into()),
                    )
                    .unwrap(),
                )
                .await
                .unwrap();
            let mut user = tenant_user("s1");
            user.product_id = Some("commerce".into());
            let resp = clear_session_product(
                user,
                headers_same_origin(),
                State(sessions.clone()),
                State(SecureSessionCookie(false)),
            )
            .await
            .expect("clear");
            let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["scope"], "tenant_base");
            assert!(body["product_id"].is_null());
            assert!(sessions.get("s1").await.unwrap().is_none());
            let list = sessions.list_sessions().await.unwrap();
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].scope.as_str(), "tenant_base");
            assert!(list[0].product_id.is_none());
        }

        #[tokio::test]
        async fn bind_ungranted_product_is_forbidden() {
            let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
            sessions
                .create(
                    SessionRecord::build(
                        "s1",
                        "u1",
                        vec![],
                        1,
                        Some("admin".into()),
                        unix_now(),
                        Some(unix_now() + 3600),
                        TenantBinding::tenant("t1"),
                        None,
                    )
                    .unwrap(),
                )
                .await
                .unwrap();
            let products = Arc::new(ProductRegistry::from_catalog(two_products(&product_apps())));
            let err = bind_session_product(
                tenant_user("s1"),
                headers_same_origin(),
                State(seed_catalog().await),
                State(products),
                State(sessions),
                State(SecureSessionCookie(false)),
                Json(BindProductIn {
                    product_id: "content".into(),
                }),
            )
            .await
            .expect_err("ungranted");
            assert!(
                matches!(err, WebError::Forbidden(ref code) if code == "product_not_granted"),
                "{err:?}"
            );
        }
    }
}
