//! Tenant registry: platform-operator CRUD for deployment tenants.

use super::{require_perm, SharedCatalog, SharedInvalidation, SharedUsers};
use crate::app_catalog::SharedAppCatalog;
use crate::catalog::{TenantRecord, TenantStatus};
use crate::product_catalog::SharedProductCatalog;
use crate::tenant::{SharedTenantScope, TenantScope};
use crate::tenant_provision::provision_new_tenant;
use axum::extract::{Path, Query, State};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_kernel::core::{validate_tenant_id, SINGLE_TENANT_ID};
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(super) fn require_console_admin(user: &CurrentUser) -> Result<(), WebError> {
    if crate::tenant::is_platform_admin_actor(user) {
        Ok(())
    } else {
        Err(WebError::Forbidden("platform_admin_required".into()))
    }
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

fn validate_tenant_product_with(
    tenant: &TenantRecord,
    scope: &TenantScope,
    known: impl Fn(&str) -> bool,
) -> Result<(), WebError> {
    match scope {
        TenantScope::Single => {
            if tenant
                .product_id
                .as_deref()
                .map(str::trim)
                .is_some_and(|value| !value.is_empty())
            {
                return Err(WebError::BadRequest("product_mode_single".into()));
            }
        }
        TenantScope::Multi => {
            let product_id = tenant
                .product_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| WebError::BadRequest("product_required".into()))?;
            if !known(product_id) {
                return Err(WebError::BadRequest("product_invalid".into()));
            }
        }
    }
    Ok(())
}

fn validate_tenant_product(
    tenant: &TenantRecord,
    scope: &TenantScope,
    products: &crate::product_catalog::ProductCatalog,
) -> Result<(), WebError> {
    validate_tenant_product_with(tenant, scope, |id| products.get(id).is_some())
}

fn normalize_product_id(tenant: &mut TenantRecord, scope: &TenantScope) {
    match scope {
        TenantScope::Single => {
            tenant.product_id = None;
        }
        TenantScope::Multi => {
            tenant.product_id = tenant
                .product_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
        }
    }
}

/// Validate the submitted product against the deploy scope, then normalize it.
///
/// Validation runs first so `single` mode rejects a submitted `product_id`
/// (`product_mode_single`) instead of silently clearing it before the check.
fn prepare_tenant_product(
    tenant: &mut TenantRecord,
    scope: &TenantScope,
    products: &crate::product_catalog::ProductCatalog,
) -> Result<(), WebError> {
    validate_tenant_product(tenant, scope, products)?;
    normalize_product_id(tenant, scope);
    Ok(())
}

fn now_unix() -> u64 {
    forge_auth::unix_now()
}

pub(super) async fn list_tenants(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(_users): State<SharedUsers>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.access")?;
    require_console_admin(&user)?;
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
    let mut user_counts: HashMap<String, u64> = HashMap::new();
    for tenant in &tenants {
        let n = catalog
            .list_memberships_for_tenant(tenant.id.clone())
            .await
            .map_err(WebError::Internal)?
            .len() as u64;
        if n > 0 {
            user_counts.insert(tenant.id.clone(), n);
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
            json!({
                "id": tenant.id,
                "name": tenant.name,
                "status": tenant.status.as_str(),
                "description": tenant.description,
                "product_id": tenant.product_id,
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

/// Create body: the tenant row plus an optional first tenant administrator.
///
/// Platform operators hold no membership (ADR-031), so the first administrator
/// of a new tenant is named explicitly and receives the cloned admin role ids.
#[derive(Deserialize)]
pub(super) struct CreateTenantBody {
    #[serde(flatten)]
    tenant: TenantRecord,
    #[serde(default)]
    admin_user_id: Option<String>,
}

pub(super) async fn create_tenant(
    user: CurrentUser,
    State(users): State<SharedUsers>,
    State(catalog): State<SharedCatalog>,
    State(products): State<SharedProductCatalog>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(body): Json<CreateTenantBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.create")?;
    require_console_admin(&user)?;
    let mut tenant = body.tenant;
    let bootstrap_user = body
        .admin_user_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    if let Some(admin_id) = bootstrap_user.as_deref() {
        let Some(account) = users.find_by_id(admin_id).await.map_err(WebError::from)? else {
            return Err(WebError::NotFound);
        };
        if crate::tenant::is_platform_admin(&account) {
            return Err(WebError::BadRequest(
                "platform_admin_membership_exclusive".into(),
            ));
        }
    }
    tenant.name = tenant.name.trim().to_string();
    tenant.description = tenant.description.map(|value| value.trim().to_string());
    validate_shape(&tenant)?;
    prepare_tenant_product(&mut tenant, scope.as_ref(), products.as_ref())?;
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
    // No tenant without cloned defaults: roles are cloned from the platform
    // templates in the same transaction. A named bootstrap user also receives the
    // first tenant-administrator membership on those cloned role ids.
    let provisioned = provision_new_tenant(catalog.as_ref(), tenant, bootstrap_user)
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

pub(super) async fn update_tenant(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(products): State<SharedProductCatalog>,
    State(apps): State<SharedAppCatalog>,
    State(scope): State<SharedTenantScope>,
    State(inv): State<SharedInvalidation>,
    State(audit): State<SharedAudit>,
    Json(mut tenant): Json<TenantRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.update")?;
    require_console_admin(&user)?;
    let id =
        validate_tenant_id(id.trim()).map_err(|_| WebError::BadRequest("tenant_invalid".into()))?;
    let before = catalog
        .get_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    tenant.id = id;
    tenant.name = tenant.name.trim().to_string();
    tenant.description = tenant.description.map(|value| value.trim().to_string());
    validate_shape(&tenant)?;
    prepare_tenant_product(&mut tenant, scope.as_ref(), products.as_ref())?;
    if tenant.status == TenantStatus::Disabled && tenant.id == SINGLE_TENANT_ID {
        return Err(WebError::BadRequest("tenant.default_immutable".into()));
    }
    tenant.created_at = before.created_at;
    tenant.updated_at = now_unix();
    if before.product_id != tenant.product_id {
        let entitled = crate::entitlement::entitled_app_keys(
            products.as_ref(),
            scope.as_ref(),
            tenant.product_id.as_deref(),
            apps.as_ref(),
        );
        // Tenant row + out-of-entitlement tenant grants commit together.
        let removed = catalog
            .update_tenant_with_entitlement(tenant.clone(), entitled.iter().cloned().collect())
            .await
            .map_err(WebError::Internal)?;
        // A user may hold only a deployment grant for a removed app; no tenant
        // grant row exists to prune them. Revoke every tenant member so stale
        // bindings cannot outlive the product change.
        let members = catalog
            .list_memberships_for_tenant(tenant.id.clone())
            .await
            .map_err(WebError::Internal)?;
        let mut affected: BTreeSet<String> = removed
            .into_iter()
            .map(|grant| grant.user_id)
            .collect();
        affected.extend(members.into_iter().map(|membership| membership.user_id));
        for user_id in affected {
            if let Some(account) = users
                .find_by_id(&user_id)
                .await
                .map_err(WebError::from)?
            {
                if !crate::tenant::is_platform_admin(&account) {
                    let _ = inv.bump_perm_version(&account.id).await;
                    let _ = inv.revoke_user_sessions(&account.id).await;
                }
            }
        }
    } else {
        catalog
            .save_tenant(tenant.clone())
            .await
            .map_err(WebError::Internal)?;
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
                if !crate::tenant::is_platform_admin(&account) {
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
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.delete")?;
    require_console_admin(&user)?;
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
    // ADR-030: grants never outlive a tenant — cascade its tenant-scoped rows
    // (deployment grants are unrelated to the tenant and stay).
    catalog
        .delete_app_grants_for_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?;
    catalog
        .delete_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?;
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
        let attrs = AttrMap::new().set("tenant", "default");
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

                is_platform_admin: true,
            },
            identity: Identity {
                user_id: Some("root".into()),
                entry: None,
                attrs,
                perm_version: 1,
            },

            tenant: forge_auth::TenantBinding::single_default(),
            app_key: None,
        }
    }

    fn tenant(id: &str) -> TenantRecord {
        TenantRecord {
            id: id.into(),
            name: format!("Tenant {id}"),
            status: TenantStatus::Active,
            description: None,
            product_id: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn empty_products() -> SharedProductCatalog {
        Arc::new(
            crate::product_catalog::ProductCatalog::build(
                vec![],
                &crate::app_catalog::AppCatalog::default(),
            )
            .expect("products"),
        )
    }

    fn scope_single() -> SharedTenantScope {
        Arc::new(TenantScope::Single)
    }

    fn empty_apps() -> SharedAppCatalog {
        Arc::new(crate::app_catalog::AppCatalog::default())
    }

    #[tokio::test]
    async fn tenant_registry_lifecycle_and_guards() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        let inv: SharedInvalidation = Arc::new(CountingInv::default());
        let audit: SharedAudit = Arc::new(MemoryAuditLog::new());
        let products = empty_products();
        let scope = scope_single();
        let apps = empty_apps();

        let created = create_tenant(
            admin(),
            State(users.clone()),
            State(catalog.clone()),
            State(products.clone()),
            State(scope.clone()),
            State(audit.clone()),
            Json(CreateTenantBody {
                tenant: tenant("tenant-c"),
                admin_user_id: None,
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
            State(products.clone()),
            State(scope.clone()),
            State(audit.clone()),
            Json(CreateTenantBody {
                tenant: TenantRecord {
                    id: String::new(),
                    name: "Auto Tenant".into(),
                    status: TenantStatus::Active,
                    description: None,
                    product_id: None,
                    created_at: 0,
                    updated_at: 0,
                },
                admin_user_id: None,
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
            State(audit.clone()),
            Json(disabled),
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

                is_platform_admin: false,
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
            State(audit.clone()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("tenant has users"), "{err:?}");

        let _ = create_tenant(
            admin(),
            State(users.clone()),
            State(catalog.clone()),
            State(products.clone()),
            State(scope.clone()),
            State(audit.clone()),
            Json(CreateTenantBody {
                tenant: tenant("tenant-d"),
                admin_user_id: None,
            }),
        )
        .await
        .unwrap();
        let _ = delete_tenant(
            admin(),
            Path("tenant-d".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(audit.clone()),
        )
        .await
        .unwrap();

        assert!(create_tenant(
            admin(),
            State(users.clone()),
            State(catalog.clone()),
            State(products.clone()),
            State(scope.clone()),
            State(audit.clone()),
            Json(CreateTenantBody {
                tenant: tenant("Bad/Tenant"),
                admin_user_id: None,
            }),
        )
        .await
        .is_err());
        assert!(delete_tenant(
            admin(),
            Path("default".into()),
            State(catalog),
            State(users),
            State(audit),
        )
        .await
        .is_err());
    }
}

#[cfg(test)]
mod product_tests {
    use super::*;
    use crate::catalog::{AppGrantRecord, AppGrantScope, TenantRecord, TenantStatus};

    fn tenant(product_id: Option<&str>) -> TenantRecord {
        TenantRecord {
            id: "t1".into(),
            name: "T1".into(),
            status: TenantStatus::Active,
            description: None,
            product_id: product_id.map(str::to_string),
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn multi_requires_product() {
        let err = validate_tenant_product_with(&tenant(None), &TenantScope::Multi, |_| true)
            .unwrap_err();
        assert!(matches!(err, WebError::BadRequest(_)));
    }

    #[test]
    fn multi_rejects_unknown_product() {
        let err = validate_tenant_product_with(
            &tenant(Some("gone")),
            &TenantScope::Multi,
            |id| id == "commerce.suite",
        )
        .unwrap_err();
        assert!(matches!(err, WebError::BadRequest(_)));
    }

    #[test]
    fn single_rejects_product() {
        let err = validate_tenant_product_with(
            &tenant(Some("commerce.suite")),
            &TenantScope::Single,
            |_| true,
        )
        .unwrap_err();
        assert!(matches!(err, WebError::BadRequest(_)));
    }

    #[test]
    fn single_mode_rejects_before_normalization() {
        let mut tenant = tenant(Some("commerce.suite"));
        let products = crate::product_catalog::ProductCatalog::default();
        let err = prepare_tenant_product(&mut tenant, &TenantScope::Single, &products).unwrap_err();
        assert!(matches!(err, WebError::BadRequest(_)));
        assert_eq!(tenant.product_id.as_deref(), Some("commerce.suite"));
    }

    #[test]
    fn multi_accepts_known_product() {
        assert!(validate_tenant_product_with(
            &tenant(Some("commerce.suite")),
            &TenantScope::Multi,
            |id| id == "commerce.suite"
        )
        .is_ok());
    }

    #[tokio::test]
    async fn product_change_revokes_all_tenant_member_sessions() {
        use crate::app_catalog::AppCatalog;
        use crate::catalog::MemoryCatalog;
        use crate::product_catalog::{Product, ProductCatalog};
        use crate::routes::{SharedCatalog, SharedUsers};
        use forge_admin_runtime::{ApplicationSurface, MemoryAuditLog, ShellIncludes};
        use forge_auth::{MemoryUserDirectory, UserAccount, UserStatus};
        use forge_kernel::core::AttrMap;
        use forge_kernel::module::{ModuleDescriptor, ModuleKind};
        use std::sync::Arc;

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
                    attrs: AttrMap::new().set("tenant", "default"),
                    allowed_entries: vec![],
                    locale: "en-US".into(),
                    is_platform_admin: true,
                },
                identity: forge_kernel::core::Identity::default(),
                tenant: forge_auth::TenantBinding::single_default(),
                app_key: None,
            }
        }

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
        let apps = Arc::new(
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
            .expect("apps"),
        );
        let products = Arc::new(
            ProductCatalog::build(
                vec![
                    Product {
                        id: "commerce".into(),
                        title: "C".into(),
                        title_i18n: Default::default(),
                        apps: vec!["forge.app.mall".into()],
                    },
                    Product {
                        id: "content".into(),
                        title: "T".into(),
                        title_i18n: Default::default(),
                        apps: vec!["forge.app.cms".into()],
                    },
                ],
                &apps,
            )
            .expect("products"),
        );
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        let inv = Arc::new(Recorder::default());
        let audit: SharedAudit = Arc::new(MemoryAuditLog::new());
        let scope: SharedTenantScope = Arc::new(TenantScope::Multi);

        let before = tenant(Some("commerce"));
        catalog.save_tenant(before).await.unwrap();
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
                is_platform_admin: false,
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
        // Deployment grant survives; the tenant grant is pruned by the
        // entitlement transaction.
        catalog
            .save_app_grant(
                AppGrantRecord::new(
                    "u1",
                    "forge.app.mall",
                    AppGrantScope::Deployment,
                    None,
                    0,
                )
                .unwrap(),
            )
            .await
            .unwrap();
        catalog
            .save_app_grant(
                AppGrantRecord::new(
                    "u1",
                    "forge.app.mall",
                    AppGrantScope::Tenant,
                    Some("t1".into()),
                    0,
                )
                .unwrap(),
            )
            .await
            .unwrap();

        let after = tenant(Some("content"));
        let _ = update_tenant(
            platform_admin(),
            Path("t1".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(products),
            State(apps),
            State(scope),
            State(inv.clone()),
            State(audit),
            Json(after),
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

        let grants = catalog.list_app_grants("u1".to_string()).await.unwrap();
        assert!(grants.iter().all(|grant| {
            !(grant.scope == AppGrantScope::Tenant && grant.app_key == "forge.app.mall")
        }));
        assert!(grants.iter().any(|grant| {
            grant.scope == AppGrantScope::Deployment && grant.app_key == "forge.app.mall"
        }));
    }

}
