//! Default-deny Admin product scope layer (ADR-030 / v7).

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::json;

fn product_selection_required() -> Response {
    (
        StatusCode::FORBIDDEN,
        axum::Json(json!({ "code": forge_module_system::PRODUCT_SELECTION_REQUIRED })),
    )
        .into_response()
}

fn product_scope_denied() -> Response {
    (
        StatusCode::FORBIDDEN,
        axum::Json(json!({ "code": forge_module_system::PRODUCT_SCOPE_DENIED })),
    )
        .into_response()
}

/// Default-deny Admin route scope gate: GLOBAL exempt; else the session
/// product's application allowlist.
///
/// Auth middleware attaches [`forge_auth::AuthSession`] (not `CurrentUser`);
/// this layer mirrors the `CurrentUser` extractor so the gate sees the same
/// principal handlers do.
pub async fn product_scope_layer(
    State(resolver): State<forge_module_system::SharedShellResolver>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path().to_string();
    if crate::wiring::admin_scope::is_global_admin_path(&path) || !path.starts_with("/admin/") {
        return next.run(request).await;
    }
    let Some(session) = request.extensions().get::<forge_auth::AuthSession>().cloned() else {
        // No session extension: unauthenticated or a principal that never bound
        // an Admin session (fail closed on scoped routes).
        return product_selection_required();
    };
    let user = forge_auth::CurrentUser::from_auth_session(&session);
    let tenant = match &user.tenant {
        forge_auth::TenantBinding::Tenant { tenant_id } => Some(tenant_id.as_str()),
        forge_auth::TenantBinding::Global => None,
    };
    // The product is the only session scope: the union of its applications'
    // shell prefixes.
    let Some(product_id) = user.product_id.as_deref() else {
        return product_selection_required();
    };
    let allowed = match resolver.resolve_product_scope(tenant, product_id).await {
        Ok(Some(prefixes)) => prefixes,
        Ok(None) => return product_scope_denied(),
        Err(error) => {
            tracing::error!(error = %error, product_id, "product scope resolve failed");
            Vec::new()
        }
    };
    match forge_auth::evaluate_product_scope(&user, &path, &allowed) {
        forge_auth::ProductScopeDecision::Allow => next.run(request).await,
        forge_auth::ProductScopeDecision::SelectionRequired => product_selection_required(),
        forge_auth::ProductScopeDecision::Denied => product_scope_denied(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::middleware::{self, Next as AxumNext};
    use forge_auth::{AuthSession, SessionRecord, TenantBinding, UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity};
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use forge_module_system::{
        AppShellIndex, AppShellView, CatalogStore, MemoryCatalog, Product, ProductCatalog,
        ProductRegistry, SharedShellResolver, ShellResolver, TenantScope,
    };
    use std::sync::Arc;
    use tower::ServiceExt;

    fn account(is_super_admin: bool) -> UserAccount {
        UserAccount {
            id: "u1".into(),
            username: "u1".into(),
            password: String::new(),
            status: UserStatus::Active,
            permissions: vec![],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_super_admin,
        }
    }

    fn auth_session(product_id: Option<&str>, is_super_admin: bool) -> AuthSession {
        AuthSession {
            session: SessionRecord {
                session_id: "s1".into(),
                user_id: "u1".into(),
                permissions: vec![],
                perm_version: 1,
                entry_id: Some("admin".into()),
                created_at_unix: 0,
                expires_at_unix: None,
                tenant: TenantBinding::tenant("default"),
                product_id: product_id.map(str::to_string),
            },
            user: account(is_super_admin),
            identity: Identity::default(),
        }
    }

    fn resolver(index: AppShellIndex) -> SharedShellResolver {
        let catalog: Arc<dyn CatalogStore> = Arc::new(MemoryCatalog::default());
        Arc::new(ShellResolver::new(
            Arc::new(index),
            Arc::new(ProductRegistry::from_catalog(ProductCatalog::default())),
            catalog,
            TenantScope::Single,
            std::time::Duration::from_secs(60),
        ))
    }

    fn empty_resolver() -> SharedShellResolver {
        resolver(AppShellIndex::default())
    }

    async fn call(
        index: SharedShellResolver,
        path: &str,
        session: Option<AuthSession>,
    ) -> Response {
        async fn attach_session(
            State(session): State<Option<AuthSession>>,
            mut request: Request,
            next: AxumNext,
        ) -> Response {
            if let Some(session) = session {
                request.extensions_mut().insert(session);
            }
            next.run(request).await
        }

        let app = axum::Router::new()
            .route(path, axum::routing::get(|| async { "ok" }))
            .layer(middleware::from_fn_with_state(index, product_scope_layer))
            .layer(middleware::from_fn_with_state(session, attach_session));
        app.oneshot(
            Request::builder()
                .uri(path)
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response")
    }

    async fn body_code(response: Response) -> String {
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
        value["code"].as_str().unwrap_or("").to_string()
    }

    /// No AuthSession extension at all (pre-auth / broken mount).
    #[tokio::test]
    async fn missing_auth_session_is_rejected() {
        let response = call(empty_resolver(), "/admin/users", None).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(body_code(response).await, "product_selection_required");
    }

    /// Interim API Key / unbound session: AuthSession present, no product.
    #[tokio::test]
    async fn unbound_session_requires_product_selection() {
        let response = call(
            empty_resolver(),
            "/admin/users",
            Some(auth_session(None, false)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(body_code(response).await, "product_selection_required");
    }

    #[tokio::test]
    async fn bound_product_allows_listed_prefix() {
        let response = call(
            resolver_with_product(),
            "/admin/mall",
            Some(auth_session(Some("commerce.suite"), false)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn bound_product_denies_unlisted_prefix() {
        let response = call(
            resolver_with_product(),
            "/admin/roles",
            Some(auth_session(Some("commerce.suite"), false)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(body_code(response).await, "product_scope_denied");
    }

    /// A product id outside the catalog fails closed instead of falling back to
    /// an application binding.
    #[tokio::test]
    async fn unknown_product_is_denied() {
        let response = call(
            resolver_with_product(),
            "/admin/mall",
            Some(auth_session(Some("retired.suite"), false)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(body_code(response).await, "product_scope_denied");
    }

    #[tokio::test]
    async fn platform_admin_without_scope_binding_is_denied() {
        let response = call(
            empty_resolver(),
            "/admin/users",
            Some(auth_session(None, true)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(body_code(response).await, "product_selection_required");
    }

    fn view(app_key: &str, prefix: &str) -> AppShellView {
        AppShellView {
            app_key: app_key.into(),
            packs: vec![],
            projected_menu_ids: vec![],
            own_route_prefixes: vec![],
            hosted_route_prefixes: vec![],
            allowed_route_prefixes: vec![prefix.into()],
        }
    }

    fn surface(home: &str, sort: i32) -> forge_admin_runtime::ApplicationSurface {
        forge_admin_runtime::ApplicationSurface {
            title: home.into(),
            title_i18n: Default::default(),
            icon: None,
            sort,
            home_path: home.into(),
            includes: Default::default(),
        }
    }

    fn resolver_with_product() -> SharedShellResolver {
        let index = AppShellIndex::from_views(vec![
            view("forge.app.mall", "/admin/mall"),
            view("forge.app.cms", "/admin/cms"),
        ]);
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
        ];
        let surfaces = vec![
            ("forge.module.mall".into(), surface("/biz/mall", 10)),
            ("forge.module.cms".into(), surface("/content/cms", 20)),
        ];
        let apps = forge_module_system::app_catalog::AppCatalog::build(&descriptors, &surfaces)
            .expect("apps");
        let products = ProductCatalog::build(
            vec![Product {
                id: "commerce.suite".into(),
                title: "Commerce".into(),
                apps: vec!["forge.app.mall".into(), "forge.app.cms".into()],
                home_path: "/biz/mall".into(),
                ..Default::default()
            }],
            &apps,
        )
        .expect("products");
        Arc::new(ShellResolver::new(
            Arc::new(index),
            Arc::new(ProductRegistry::from_catalog(products)),
            Arc::new(MemoryCatalog::default()),
            TenantScope::Single,
            std::time::Duration::from_secs(60),
        ))
    }

    fn auth_session_product(product_id: &str) -> AuthSession {
        let mut session = auth_session(None, false);
        session.session.product_id = Some(product_id.into());
        session
    }

    #[tokio::test]
    async fn product_scope_allows_every_application_in_the_product() {
        let response = call(
            resolver_with_product(),
            "/admin/cms",
            Some(auth_session_product("commerce.suite")),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn product_scope_denies_routes_outside_the_product() {
        let response = call(
            resolver_with_product(),
            "/admin/crm",
            Some(auth_session_product("commerce.suite")),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(body_code(response).await, "product_scope_denied");
    }
}
