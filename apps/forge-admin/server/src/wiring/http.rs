//! Axum router assembly, OpenAPI document, URL generator.

use crate::config::AppConfig;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use forge_admin_runtime::AdminResourceSpec;
use forge_auth::{auth_session_required, MemberAuthState, SharedAuth};
use forge_contracts::storage::ObjectStore;
use forge_data_postgres::PgDatabase;
use forge_jobs::JobQueue;
use forge_module_system::PgIdempotencyStore;
use forge_web_axum::{
    access_log_middleware, cors_middleware, idempotency_middleware, install_metrics,
    rate_limit_middleware, request_id_middleware, security_headers_middleware, timeout_middleware,
    CorsConfig, IdempotencyStore, Metrics, OpenApiBuilder, OpenApiInfo, RateLimitConfig,
    RouteCatalog, TracingAccessLog,
};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

pub struct HttpBundle {
    pub router: Router,
}

#[derive(Clone)]
struct HostHttpState {
    openapi: Arc<Value>,
    metrics: Arc<Metrics>,
    metrics_token: Option<String>,
    ready: crate::http::ReadyDeps,
}

pub struct AssembleHttpInput<'a> {
    pub config: &'a AppConfig,
    pub db: &'a PgDatabase,
    pub auth: SharedAuth,
    pub public_routes: Router,
    pub public_catalog: RouteCatalog,
    pub protected_routes: Router,
    pub protected_catalog: RouteCatalog,
    pub member_routes: Router,
    pub member_catalog: RouteCatalog,
    /// Required when `member_catalog` is non-empty (ADR-029).
    pub member_auth: Option<MemberAuthState>,
    /// Active TenantProduct instance resolver for explicit product scope headers.
    pub tenant_products: Option<Arc<dyn forge_auth::TenantProductInstanceResolver>>,
    pub objects: Arc<dyn ObjectStore>,
    pub job_queue: Arc<dyn JobQueue>,
    pub messaging_enabled: bool,
    pub integrations_enabled: bool,
    pub resources: &'a [AdminResourceSpec],
    pub effective_permissions: Arc<dyn forge_auth::EffectivePermissionsResolver>,
}

pub(crate) async fn public_product_scope_middleware(
    resolver: Option<Arc<dyn forge_auth::TenantProductInstanceResolver>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let Some(raw) = forge_auth::tenant_product_from_headers(req.headers()) else {
        return next.run(req).await;
    };
    let Some(resolver) = resolver else {
        return forge_web_axum::WebError::Forbidden("tenant_product_invalid".into())
            .into_response();
    };
    match resolver.resolve(&raw).await {
        Ok(Some(scope)) => {
            let tenant = forge_kernel::core::TenantContext::Tenant(scope.tenant_id.clone());
            forge_kernel::core::with_tenant(
                tenant,
                forge_kernel::core::with_tenant_product(scope, next.run(req)),
            )
            .await
        }
        _ => {
            forge_web_axum::WebError::Forbidden("tenant_product_invalid".into()).into_response()
        }
    }
}

pub fn assemble(input: AssembleHttpInput<'_>) -> Result<HttpBundle, String> {
    let AssembleHttpInput {
        config,
        db,
        auth,
        public_routes,
        public_catalog,
        protected_routes,
        protected_catalog,
        member_routes,
        member_catalog,
        member_auth,
        tenant_products,
        objects,
        job_queue,
        messaging_enabled,
        integrations_enabled,
        resources,
        effective_permissions,
    } = input;

    let http_metrics = Arc::new(Metrics::new());
    install_metrics(http_metrics.clone());

    let mut catalog = RouteCatalog::new();
    catalog.merge(public_catalog);
    catalog.merge(protected_catalog);
    let member_has_routes = !member_catalog.routes().is_empty();
    catalog.merge(member_catalog);
    let host_routes = [
        (http::Method::GET, "/health"),
        (http::Method::GET, "/ready"),
        (http::Method::GET, "/metrics"),
    ];
    for (method, path) in host_routes {
        let key = format!("{method} {path}");
        if catalog.routes().contains_key(&key) {
            return Err(format!(
                "host route collides with a Module contribution: {key}"
            ));
        }
        catalog = catalog.route(method, path);
    }
    if config.expose_docs {
        for (method, path) in [
            (http::Method::GET, "/docs"),
            (http::Method::GET, "/openapi.json"),
        ] {
            let key = format!("{method} {path}");
            if catalog.routes().contains_key(&key) {
                return Err(format!(
                    "host route collides with a Module contribution: {key}"
                ));
            }
            catalog = catalog.route(method, path);
        }
    }

    let mut openapi_docs = crate::openapi::with_product_schemas(
        OpenApiBuilder::new(
            OpenApiInfo::new("forge-admin", "0.1.0")
                .description("Forge Admin product host (Module / Bundle / Profile)"),
        )
        .with_bearer_auth()
        .with_error_envelope(),
    );
    openapi_docs = crate::openapi::document_host_ops(openapi_docs, config.expose_docs);
    openapi_docs = crate::openapi::document_system_routes(openapi_docs);
    openapi_docs = crate::openapi::document_product_routes(openapi_docs);
    if messaging_enabled {
        openapi_docs = crate::openapi::document_messaging_routes(openapi_docs);
    }
    if integrations_enabled {
        openapi_docs = crate::openapi::document_integrations_routes(openapi_docs);
    }
    openapi_docs = crate::openapi::document_ai_admin_routes(openapi_docs);
    openapi_docs = crate::openapi::document_mall_routes(openapi_docs);
    openapi_docs = crate::openapi::document_cms_routes(openapi_docs);
    openapi_docs = crate::openapi::document_distribution_routes(openapi_docs);
    if catalog_has_prefix(&catalog, "/admin/settings") {
        openapi_docs = crate::openapi::document_settings_routes(openapi_docs);
    }
    if catalog_has_prefix(&catalog, "/member/auth/")
        || catalog_has_prefix(&catalog, "/admin/members")
    {
        #[cfg(feature = "member")]
        {
            openapi_docs = crate::openapi::document_member_routes(openapi_docs);
        }
    }
    if catalog_has_prefix(&catalog, "/admin/jobs") {
        openapi_docs = crate::openapi::document_task_routes(openapi_docs);
    }
    if catalog_has_prefix(&catalog, "/admin/files") {
        openapi_docs = crate::openapi::document_storage_routes(openapi_docs);
    }
    // Every contributed AdminResource mounts CRUD routes in `mount_product_routes`,
    // so the OpenAPI document must cover them all.
    openapi_docs = crate::openapi::document_admin_specs_crud(openapi_docs, resources);
    openapi_docs = openapi_docs.retain_catalog_routes(&catalog);

    let openapi_value = openapi_docs
        .build_checked(&catalog)
        .map_err(|e| format!("openapi verified against assembled routes: {e}"))?;

    let host_state = HostHttpState {
        openapi: Arc::new(openapi_value.clone()),
        metrics: http_metrics.clone(),
        metrics_token: config.metrics_token.clone(),
        ready: crate::http::ReadyDeps {
            db: db.clone(),
            objects,
            queue: job_queue,
        },
    };

    let login_limit = Arc::new(
        RateLimitConfig::new(120, Duration::from_secs(60)).trust_forwarded(config.trust_forwarded),
    );
    // Separate limiter instance for member tree (ADR-029); do not share public's.
    let member_limit = Arc::new(
        RateLimitConfig::new(120, Duration::from_secs(60)).trust_forwarded(config.trust_forwarded),
    );
    let public = public_routes
        .layer(axum::middleware::from_fn({
            let resolver = tenant_products.clone();
            move |req, next| {
                let resolver = resolver.clone();
                async move { public_product_scope_middleware(resolver, req, next).await }
            }
        }))
        .layer(axum::middleware::from_fn({
            let login_limit = login_limit.clone();
            move |req, next| {
                let login_limit = login_limit.clone();
                async move { rate_limit_middleware(login_limit, req, next).await }
            }
        }));
    let idempotency: Arc<dyn IdempotencyStore> = Arc::new(PgIdempotencyStore::new(db.clone()));
    let control_plane_policy = crate::control_plane::ControlPlanePolicy::from_env()
        .map_err(|error| format!("control-plane policy: {error}"))?;
    let require_admin_mfa = control_plane_policy.require_admin_mfa();
    let protected = protected_routes
        .layer(axum::middleware::from_fn(crate::wiring::rate_limit::product_rate_limit_middleware))
        .layer(axum::middleware::from_fn({
            let idempotency = idempotency.clone();
            move |req, next| {
                let idempotency = idempotency.clone();
                async move { idempotency_middleware(idempotency, req, next).await }
            }
        }))
        .layer(
            auth_session_required(auth)
                .with_resolver(effective_permissions)
                .with_admin_mfa_requirement(require_admin_mfa),
        );

    let member = if member_has_routes {
        let auth = member_auth.ok_or_else(|| {
            "member_routes contributed but MemberAuthState was not provided (ADR-029)".to_string()
        })?;
        member_routes
            .layer(axum::middleware::from_fn({
                let member_limit = member_limit.clone();
                move |req, next| {
                    let member_limit = member_limit.clone();
                    async move { rate_limit_middleware(member_limit, req, next).await }
                }
            }))
            .layer(forge_auth::member_session_required(auth))
    } else {
        member_routes
    };

    let mut cors = CorsConfig::default();
    if !config.member_cors_origins.is_empty() {
        cors = cors
            .allow_origins(config.member_cors_origins.clone())
            .map_err(|error| format!("FORGE_MEMBER_CORS_ORIGINS: {error}"))?;
    }
    let cors = cors;
    let access_log = Arc::new(TracingAccessLog);

    let mut host_routes = Router::new()
        .route("/health", get(crate::http::health))
        .route("/ready", get(ready_handler))
        .route("/metrics", get(metrics_handler));
    if config.expose_docs {
        host_routes = host_routes
            .route("/docs", get(crate::http::docs))
            .route("/openapi.json", get(openapi_handler));
    }
    let host_routes = host_routes.with_state(host_state);

    let api = Router::new()
        .merge(host_routes)
        .merge(public)
        .merge(protected)
        .merge(member);
    let api = super::control_plane::apply(
        api,
        control_plane_policy,
        config.trust_forwarded,
    );
    let api = api
        .layer(axum::middleware::from_fn({
            let access_log = access_log.clone();
            move |req, next| {
                let access_log = access_log.clone();
                async move { access_log_middleware(access_log, req, next).await }
            }
        }))
        .layer(axum::middleware::from_fn(request_id_middleware))
        .layer(axum::middleware::from_fn({
            let cors = cors.clone();
            move |req, next| {
                let cors = cors.clone();
                async move { cors_middleware(cors, req, next).await }
            }
        }))
        .layer(axum::middleware::from_fn(security_headers_middleware))
        .layer(axum::middleware::from_fn(
            |req: axum::extract::Request, next: axum::middleware::Next| async move {
                if bypasses_request_timeout(&req) {
                    next.run(req).await
                } else {
                    timeout_middleware(Duration::from_secs(30), req, next).await
                }
            },
        ));

    Ok(HttpBundle { router: api })
}

/// Streaming and long-lived responses own their lifetime; a generic request
/// deadline must not cut them at 30 seconds.
fn bypasses_request_timeout(req: &axum::extract::Request) -> bool {
    let path = req.uri().path();
    if path == "/realtime/ws"
        || path.starts_with("/mcp")
        || path.starts_with("/files/")
        || path.starts_with("/admin/files/")
        || path.ends_with("/events")
        // Live provider `/models` probe may approach the adapter deadline.
        || path.ends_with("/discover-models")
        || path.ends_with("/test") && path.contains("/admin/ai/connections/")
    {
        return true;
    }
    req.headers()
        .get(http::header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("text/event-stream"))
}

fn catalog_has_prefix(catalog: &RouteCatalog, prefix: &str) -> bool {
    catalog.routes().keys().any(|key| {
        key.split_once(' ')
            .is_some_and(|(_, path)| path.starts_with(prefix))
    })
}

async fn openapi_handler(State(state): State<HostHttpState>) -> Json<Value> {
    Json((*state.openapi).clone())
}

async fn metrics_handler(
    State(state): State<HostHttpState>,
    headers: http::HeaderMap,
) -> Result<Response, forge_web_axum::WebError> {
    if let Some(expected) = &state.metrics_token {
        if crate::http::bearer_token(&headers) != Some(expected.as_str()) {
            return Err(forge_web_axum::WebError::Unauthorized(
                "metrics bearer token required".into(),
            ));
        }
    }
    let mut headers = http::HeaderMap::new();
    headers.insert(
        http::header::CONTENT_TYPE,
        http::HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
    );
    Ok((http::StatusCode::OK, headers, state.metrics.render()).into_response())
}

async fn ready_handler(State(state): State<HostHttpState>) -> Response {
    let db_ok = state.ready.db.ping().await.is_ok();
    let store_ok = match forge_contracts::storage::ObjectKey::new("forge/ready-probe") {
        Ok(key) => match state.ready.objects.head(&key).await {
            Ok(_) => true,
            Err(forge_contracts::storage::ObjectStoreError::NotFound(_)) => true,
            Err(_) => false,
        },
        Err(_) => false,
    };
    let queue_ok = state.ready.queue.stats().await.is_ok();
    let ready = db_ok && store_ok && queue_ok;
    let status = if ready {
        http::StatusCode::OK
    } else {
        http::StatusCode::SERVICE_UNAVAILABLE
    };
    (
        status,
        Json(serde_json::json!({
            "ready": ready,
            "checks": {
                "db": db_ok,
                "object_store": store_ok,
                "job_queue": queue_ok,
            }
        })),
    )
        .into_response()
}
