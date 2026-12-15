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

/// Resource-prefix → application gate (ADR-030 route scope, resource routes).
async fn app_scope_layer(
    State(scope): State<Arc<Vec<(String, String)>>>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path().to_string();
    const GLOBAL: &[&str] = &[
        "/auth",
        "/admin/apps",
        "/admin/session/app",
        "/admin/session/tenant",
        "/admin/menus",
        "/admin/meta",
        "/admin/access",
        "/openapi",
        "/health",
        "/realtime",
    ];
    if GLOBAL
        .iter()
        .any(|prefix| path == *prefix || path.starts_with(&format!("{prefix}/")))
    {
        return next.run(request).await;
    }
    let matched = scope
        .iter()
        .filter(|(prefix, _)| path == *prefix || path.starts_with(&format!("{prefix}/")))
        .max_by_key(|(prefix, _)| prefix.len());
    let Some((_, app_key)) = matched else {
        return next.run(request).await;
    };
    let Some(user) = request.extensions().get::<forge_auth::CurrentUser>().cloned() else {
        return app_selection_required();
    };
    match forge_auth::evaluate_app_scope(&user, app_key) {
        forge_auth::AppScopeDecision::Allow => next.run(request).await,
        forge_auth::AppScopeDecision::SelectionRequired => app_selection_required(),
        forge_auth::AppScopeDecision::Denied => app_scope_denied(),
    }
}

/// Merge Module contribution routers with system + Admin CRUD/meta mounts.
pub fn mount_product_routes(    mut public: axum::Router,
    mut public_catalog: RouteCatalog,
    mut protected: axum::Router,
    mut protected_catalog: RouteCatalog,
    mut member: axum::Router,
    mut member_catalog: RouteCatalog,
    input: RouteMountInput,
) -> MountedRoutes {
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
    let mut app_scope: Vec<(String, String)> = vec![(
        "/admin/app-catalog".to_string(),
        forge_module_system::app_catalog::PLATFORM_APP_KEY.to_string(),
    )];
    let mut crud = axum::Router::new()
        .merge(mount_admin_meta::<PermissionPolicy>())
        .merge(mount_audit_log::<PermissionPolicy>());

    for spec in &input.resources {
        let prefix = spec.admin_route_prefix();
        if let Ok(Some(app_key)) =
            forge_module_system::app_catalog::app_key_for_owner(&spec.owner_id, |id| {
                crate::catalog::describe(id)
            })
        {
            app_scope.push((prefix.clone(), app_key));
        }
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

    MountedRoutes {
        public,
        public_catalog,
        protected: protected.layer(middleware::from_fn_with_state(
            Arc::new(app_scope),
            app_scope_layer,
        )),
        protected_catalog,
        member,
        member_catalog,
    }
}
