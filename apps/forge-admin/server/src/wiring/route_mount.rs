//! Mount system / Admin CRUD / meta routes after typed services exist.

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use forge_admin_runtime::{
    mount_admin_meta, mount_audit_log, mount_resource_crud, mount_saved_views, PermissionPolicy,
    SavedViewsState, SharedAdmin, SharedSavedViews,
};
use forge_auth::SharedAuth;
use forge_module_integrations::IntegrationsHttpState;
use forge_module_messaging::MessagingHttpState;
use forge_module_messaging_api::{
    ApiError, CampaignPreview, CampaignRequest, ChannelCapabilities, MessagePublisher, MsgFuture,
    NotifyRequest,
};
use forge_module_storage::{SharedStorage, StorageHttpState};
use forge_module_system::{
    protected_routes, public_routes, SharedAdminRuntime, SharedApiKeys, SharedCaptchas,
    SharedCatalog, SharedHasher, SharedInvalidation, SharedMfaPending, SharedPermissionCodes,
    SharedPublisher, SharedSessions, SharedTotpStore, SharedTotpVerifier, SharedUsers,
    SharedWebAuthn, SharedWebAuthnCreds, SystemState, TenantScope,
};
use forge_module_system_api::SharedLoginMfa;
use forge_module_task::{SharedJobAdmin, TaskHttpState};
use forge_web_axum::RouteCatalog;
use http::Method;
use serde_json::json;
use std::sync::Arc;

/// Inputs required to close [`SystemState`] and Admin SharedAdmin mounts.
pub struct RouteMountInput {
    pub app_catalog: forge_module_system::app_catalog::SharedAppCatalog,
    pub app_policy: forge_module_system::app_catalog::SharedAppAccessPolicy,
    /// Read-only application / hosted-module catalog served at `/admin/app-catalog`.
    pub app_catalog_view: std::sync::Arc<crate::catalog::AppCatalogView>,
    pub auth: SharedAuth,
    pub users: SharedUsers,
    pub sessions: SharedSessions,
    pub hasher: SharedHasher,
    pub catalog: SharedCatalog,
    pub captchas: SharedCaptchas,
    pub invalidation: SharedInvalidation,
    pub audit: forge_admin_runtime::SharedAudit,
    pub permission_codes: SharedPermissionCodes,
    pub publisher: SharedPublisher,
    pub admin: SharedAdminRuntime,
    pub login_mfa: SharedLoginMfa,
    pub totp: SharedTotpStore,
    pub totp_verifier: SharedTotpVerifier,
    pub mfa_pending: SharedMfaPending,
    pub webauthn: SharedWebAuthn,
    pub webauthn_creds: SharedWebAuthnCreds,
    pub api_keys: SharedApiKeys,
    /// Host tenant mode (`FORGE_TENANT_MODE=single|multi`).
    pub tenant_mode: crate::config::TenantMode,
    /// Add the `Secure` attribute to session cookies.
    pub cookie_secure: bool,
    pub trust_forwarded: bool,
    pub saved_views: SharedSavedViews,
    pub resources: Vec<forge_admin_runtime::AdminResourceSpec>,
    pub storage: Option<SharedStorage>,
    pub job_admin: Option<SharedJobAdmin>,
    pub messaging: Option<MessagingHttpState>,
    pub messaging_public: Option<forge_module_messaging::MessagingPublicState>,
    pub integrations: Option<IntegrationsHttpState>,
    pub realtime: Option<crate::http::RealtimeState>,
    #[cfg(feature = "member")]
    pub member_public: Option<forge_module_member::MemberPublicState>,
    #[cfg(feature = "member")]
    pub member_authenticated: Option<forge_module_member::MemberAuthHttpState>,
    #[cfg(feature = "member")]
    pub messaging_member: Option<forge_module_messaging::MessagingMemberState>,
    #[cfg(feature = "member")]
    pub member_protected: Option<forge_module_member::MemberProtectedState>,
    #[cfg(feature = "mcp-http")]
    pub mcp: Option<crate::http::mcp::McpHttpState>,
    #[cfg(feature = "agent-run")]
    pub runs: Option<crate::http::RunsGateway>,
    /// Declared `/admin/*` ownership scopes (module + host); validated at mount.
    pub admin_route_scopes: Vec<forge_admin_runtime::AdminRouteScope>,
    /// Per-app shell allowlists for the default-deny scope layer.
    pub shell_index: std::sync::Arc<forge_module_system::AppShellIndex>,
    pub shell_resolver: forge_module_system::SharedShellResolver,
    /// Tenant product entitlement catalog (Plan B).
    pub products: forge_module_system::SharedProductRegistry,
}

pub struct MountedRoutes {
    pub public: axum::Router,
    pub public_catalog: RouteCatalog,
    pub protected: axum::Router,
    pub protected_catalog: RouteCatalog,
    pub member: axum::Router,
    pub member_catalog: RouteCatalog,
}

/// No-op publisher when messaging Module is off (notify failures are ignored by callers).
#[derive(Default)]
pub struct NoopMessagePublisher;

impl MessagePublisher for NoopMessagePublisher {
    fn notify_user<'a>(
        &'a self,
        _ctx: &'a forge_kernel::core::ModuleContext,
        _key: &'a forge_kernel::core::IdempotencyKey,
        _req: NotifyRequest,
    ) -> MsgFuture<'a, String> {
        Box::pin(async { Ok(String::new()) })
    }

    fn publish_campaign<'a>(
        &'a self,
        _ctx: &'a forge_kernel::core::ModuleContext,
        _key: &'a forge_kernel::core::IdempotencyKey,
        _req: CampaignRequest,
    ) -> MsgFuture<'a, String> {
        Box::pin(async { Err(ApiError::Invalid("messaging disabled".into())) })
    }

    fn notify_recipient<'a>(
        &'a self,
        _ctx: &'a forge_kernel::core::ModuleContext,
        _key: &'a forge_kernel::core::IdempotencyKey,
        _req: forge_module_messaging_api::RecipientNotifyRequest,
    ) -> MsgFuture<'a, String> {
        Box::pin(async { Err(ApiError::Invalid("messaging disabled".into())) })
    }

    fn preview_campaign<'a>(
        &'a self,
        _ctx: &'a forge_kernel::core::ModuleContext,
        _req: &'a CampaignRequest,
    ) -> MsgFuture<'a, CampaignPreview> {
        Box::pin(async { Err(ApiError::Invalid("messaging disabled".into())) })
    }

    fn channel_capabilities(&self) -> MsgFuture<'_, ChannelCapabilities> {
        Box::pin(async { Ok(ChannelCapabilities::default()) })
    }
}

pub fn build_system_state(input: &RouteMountInput) -> SystemState {
    SystemState {
        app_catalog: input.app_catalog.clone(),
        app_policy: input.app_policy.clone(),
        shell_index: input.shell_index.clone(),
        shell_resolver: input.shell_resolver.clone(),
        products: input.products.clone(),
        auth: input.auth.clone(),
        users: input.users.clone(),
        sessions: input.sessions.clone(),
        hasher: input.hasher.clone(),
        catalog: input.catalog.clone(),
        captchas: input.captchas.clone(),
        invalidation: input.invalidation.clone(),
        audit: input.audit.clone(),
        permission_codes: input.permission_codes.clone(),
        publisher: input.publisher.clone(),
        admin: input.admin.clone(),
        login_mfa: input.login_mfa.clone(),
        totp: input.totp.clone(),
        totp_verifier: input.totp_verifier.clone(),
        mfa_pending: input.mfa_pending.clone(),
        webauthn: input.webauthn.clone(),
        webauthn_creds: input.webauthn_creds.clone(),
        api_keys: input.api_keys.clone(),
        tenant_scope: Arc::new(match input.tenant_mode {
            crate::config::TenantMode::Single => TenantScope::Single,
            crate::config::TenantMode::Multi => TenantScope::Multi,
        }),
        cookie_secure: input.cookie_secure,
        trust_forwarded: input.trust_forwarded,
    }
}

fn app_selection_required() -> Response {
    (StatusCode::FORBIDDEN, axum::Json(json!({ "code": "app_selection_required" })))
        .into_response()
}

fn app_scope_denied() -> Response {
    (StatusCode::FORBIDDEN, axum::Json(json!({ "code": "app_scope_denied" }))).into_response()
}

/// Default-deny Admin route scope gate (ADR-030): GLOBAL exempt; else allowlist.
///
/// Auth middleware attaches [`forge_auth::AuthSession`] (not `CurrentUser`);
/// this layer mirrors the `CurrentUser` extractor so the gate sees the same
/// principal handlers do.
async fn app_scope_layer(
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
        // an Admin session (fail closed on app-scoped routes).
        return app_selection_required();
    };
    let user = forge_auth::CurrentUser::from_auth_session(&session);
    let tenant = match &user.tenant {
        forge_auth::TenantBinding::Tenant { tenant_id } => Some(tenant_id.as_str()),
        forge_auth::TenantBinding::Global => None,
    };
    // A product scope is the union of its applications' shell prefixes; the
    // legacy single-application binding remains the fallback for deployments
    // without a product catalog.
    let allowed = if let Some(product_id) = user.product_id.as_deref() {
        match resolver.resolve_product_scope(tenant, product_id).await {
            Ok(Some(prefixes)) => prefixes,
            Ok(None) => return app_scope_denied(),
            Err(error) => {
                tracing::error!(error = %error, product_id, "product scope resolve failed");
                Vec::new()
            }
        }
    } else {
        let Some(bound) = user.app_key.as_deref() else {
            return app_selection_required();
        };
        match resolver.resolve(tenant, bound).await {
            Ok(resolved) => resolved
                .view
                .map(|view| view.allowed_route_prefixes)
                .unwrap_or_default(),
            Err(error) => {
                tracing::error!(error = %error, app_key = %bound, "shell resolve failed");
                Vec::new()
            }
        }
    };
    match forge_auth::evaluate_app_scope(&user, &path, &allowed) {
        forge_auth::AppScopeDecision::Allow => next.run(request).await,
        forge_auth::AppScopeDecision::SelectionRequired => app_selection_required(),
        forge_auth::AppScopeDecision::Denied => app_scope_denied(),
    }
}

/// Merge Module contribution routers with system + Admin CRUD/meta mounts.
pub fn mount_product_routes(
    mut public: axum::Router,
    mut public_catalog: RouteCatalog,
    mut protected: axum::Router,
    mut protected_catalog: RouteCatalog,
    mut member: axum::Router,
    mut member_catalog: RouteCatalog,
    input: RouteMountInput,
) -> Result<MountedRoutes, String> {
    let system = build_system_state(&input);
    let pub_sys = public_routes(system.clone());
    public = public.merge(pub_sys.router);
    public_catalog.merge(pub_sys.catalog);

    let prot_sys = protected_routes(system);
    protected = protected.merge(prot_sys.router);
    protected_catalog.merge(prot_sys.catalog);

    // Read-only application catalog: platform application scope (ADR-030 §4).
    let app_catalog_mounted = crate::http::app_catalog::protected_routes(
        crate::http::app_catalog::AppCatalogHttpState {
            view: input.app_catalog_view.clone(),
        },
    );
    protected = protected.merge(app_catalog_mounted.router);
    protected_catalog.merge(app_catalog_mounted.catalog);

    let admin: SharedAdmin<PermissionPolicy> = input.admin.clone();
    let shell_resolver = input.shell_resolver.clone();
    let mut crud = axum::Router::new()
        .merge(mount_admin_meta::<PermissionPolicy>())
        .merge(mount_audit_log::<PermissionPolicy>());

    for spec in &input.resources {
        let prefix = spec.admin_route_prefix();
        crud = crud.merge(mount_resource_crud::<PermissionPolicy>(
            prefix,
            spec.id.clone(),
        ));
    }

    let crud = crud.with_state(admin.clone());
    protected = protected.merge(crud);

    let mut admin_catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/audit")
        .route(Method::GET, "/admin/audit/export")
        .route(Method::GET, "/admin/meta")
        .route(Method::GET, "/admin/meta/resources")
        .route(Method::GET, "/admin/meta/resources/{id}")
        .route(Method::GET, "/admin/saved-views")
        .route(Method::POST, "/admin/saved-views")
        .route(Method::PATCH, "/admin/saved-views/{id}")
        .route(Method::DELETE, "/admin/saved-views/{id}");
    for spec in &input.resources {
        let prefix = spec.admin_route_prefix();
        admin_catalog = admin_catalog
            .route(Method::GET, &prefix)
            .route(Method::POST, &prefix)
            .route(Method::GET, format!("{prefix}/{{id}}"))
            .route(Method::PUT, format!("{prefix}/{{id}}"))
            .route(Method::PATCH, format!("{prefix}/{{id}}"))
            .route(Method::DELETE, format!("{prefix}/{{id}}"))
            .route(Method::GET, format!("{prefix}/export.xlsx"))
            .route(Method::POST, format!("{prefix}/import"))
            .route(Method::GET, format!("{prefix}/recycle"))
            .route(Method::POST, format!("{prefix}/recycle/{{id}}/restore"))
            .route(Method::DELETE, format!("{prefix}/recycle/{{id}}"))
            .route(Method::POST, format!("{prefix}/batch-delete"));
    }
    protected_catalog.merge(admin_catalog);

    let saved = mount_saved_views::<PermissionPolicy>().with_state(SavedViewsState {
        admin,
        store: input.saved_views,
    });
    protected = protected.merge(saved);

    if let Some(storage) = input.storage {
        let state = StorageHttpState {
            storage,
            audit: input.audit.clone(),
            tenant_scoped: input.tenant_mode.enforces_tenant(),
        };
        let public_mounted = forge_module_storage::storage_public_routes(state.clone());
        public = public.merge(public_mounted.router);
        public_catalog.merge(public_mounted.catalog);
        let mounted = forge_module_storage::storage_protected_routes(state);
        protected = protected.merge(mounted.router);
        protected_catalog.merge(mounted.catalog);
    }

    if let Some(job_admin) = input.job_admin {
        let mounted = forge_module_task::task_protected_routes(TaskHttpState {
            admin: job_admin,
            audit: input.audit.clone(),
        });
        protected = protected.merge(mounted.router);
        protected_catalog.merge(mounted.catalog);
    }

    if let Some(messaging_public) = input.messaging_public {
        let mounted = forge_module_messaging::messaging_public_routes(messaging_public);
        public = public.merge(mounted.router);
        public_catalog.merge(mounted.catalog);
    }

    if let Some(messaging) = input.messaging {
        let mounted = forge_module_messaging::messaging_protected_routes(messaging);
        protected = protected.merge(mounted.router);
        protected_catalog.merge(mounted.catalog);
    }

    if let Some(integrations) = input.integrations {
        let mounted = forge_module_integrations::integrations_protected_routes(integrations);
        protected = protected.merge(mounted.router);
        protected_catalog.merge(mounted.catalog);
    }

    if let Some(realtime) = input.realtime {
        let mounted = crate::http::realtime::protected_routes(realtime);
        protected = protected.merge(mounted.router);
        protected_catalog.merge(mounted.catalog);
    }

    #[cfg(feature = "member")]
    if let Some(member_public) = input.member_public {
        let mounted = forge_module_member::member_public_routes(member_public);
        public = public.merge(mounted.router);
        public_catalog.merge(mounted.catalog);
    }
    #[cfg(feature = "member")]
    if let Some(member_authenticated) = input.member_authenticated {
        let mounted = forge_module_member::member_authenticated_routes(member_authenticated);
        member = member.merge(mounted.router);
        member_catalog.merge(mounted.catalog);
    }
    #[cfg(feature = "member")]
    if let Some(messaging_member) = input.messaging_member {
        let mounted = forge_module_messaging::messaging_member_routes(messaging_member);
        member = member.merge(mounted.router);
        member_catalog.merge(mounted.catalog);
    }
    #[cfg(feature = "member")]
    if let Some(member_protected) = input.member_protected {
        let mounted = forge_module_member::member_protected_routes(member_protected);
        protected = protected.merge(mounted.router);
        protected_catalog.merge(mounted.catalog);
    }

    #[cfg(feature = "mcp-http")]
    if let Some(mcp) = input.mcp {
        let mounted = crate::http::mcp::protected_routes(mcp);
        protected = protected.merge(mounted.router);
        protected_catalog.merge(mounted.catalog);
    }
    #[cfg(feature = "agent-run")]
    if let Some(runs) = input.runs {
        let mounted = crate::http::runs::protected_routes(runs);
        protected = protected.merge(mounted.router);
        protected_catalog.merge(mounted.catalog);
    }

    crate::wiring::admin_scope::validate_admin_route_coverage(
        &protected_catalog,
        &input.admin_route_scopes,
    )
    .map_err(|e| {
        tracing::error!(error = %e, "admin route coverage");
        e
    })?;

    Ok(MountedRoutes {
        public,
        public_catalog,
        protected: protected.layer(middleware::from_fn_with_state(
            shell_resolver,
            app_scope_layer,
        )),
        protected_catalog,
        member,
        member_catalog,
    })
}

#[cfg(test)]
mod scope_layer_tests {
    use super::*;
    use axum::body::Body;
    use axum::middleware::Next as AxumNext;
    use forge_auth::{AuthSession, SessionRecord, TenantBinding, UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity};
    use forge_module_system::{
        AppShellIndex, AppShellView, CatalogStore, MemoryCatalog, Product,
        ProductCatalog, ProductRegistry, SharedShellResolver, ShellResolver, TenantScope,
    };
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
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

    fn auth_session(app_key: Option<&str>, is_super_admin: bool) -> AuthSession {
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
                app_key: app_key.map(str::to_string),
            product_id: None,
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

    fn index_with_mall_users() -> SharedShellResolver {
        resolver(AppShellIndex::from_views([AppShellView {
            app_key: "forge.app.mall".into(),
            packs: vec![],
            projected_menu_ids: vec![],
            own_route_prefixes: vec![],
            hosted_route_prefixes: vec![],
            allowed_route_prefixes: vec!["/admin/users".into()],
        }]))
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
            .layer(middleware::from_fn_with_state(index, app_scope_layer))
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
        assert_eq!(body_code(response).await, "app_selection_required");
    }

    /// Interim API Key / unbound session: AuthSession present, app_key None.
    #[tokio::test]
    async fn unbound_session_requires_app_selection() {
        let response = call(
            empty_resolver(),
            "/admin/users",
            Some(auth_session(None, false)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(body_code(response).await, "app_selection_required");
    }

    #[tokio::test]
    async fn bound_app_allows_listed_prefix() {
        let response = call(
            index_with_mall_users(),
            "/admin/users",
            Some(auth_session(Some("forge.app.mall"), false)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn bound_app_denies_unlisted_prefix() {
        let response = call(
            index_with_mall_users(),
            "/admin/roles",
            Some(auth_session(Some("forge.app.mall"), false)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(body_code(response).await, "app_scope_denied");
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
        assert_eq!(body_code(response).await, "app_selection_required");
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
        assert_eq!(body_code(response).await, "app_scope_denied");
    }
}
