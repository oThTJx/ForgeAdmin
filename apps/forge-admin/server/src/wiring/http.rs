//! Axum router assembly, OpenAPI document, URL generator.

use crate::config::AppConfig;
use axum::extract::{Query, State};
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
    RouteCatalog, TracingAccessLog, UrlGenerator,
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
    pub objects: Arc<dyn ObjectStore>,
    pub job_queue: Arc<dyn JobQueue>,
    pub messaging_enabled: bool,
    pub integrations_enabled: bool,
    pub resources: &'a [AdminResourceSpec],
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
        objects,
        job_queue,
        messaging_enabled,
        integrations_enabled,
        resources,
    } = input;

    let http_metrics = Arc::new(Metrics::new());
    install_metrics(http_metrics.clone());

    let mut catalog = RouteCatalog::new();
    catalog.merge(public_catalog);
    catalog.merge(protected_catalog);
    let member_has_routes = !member_catalog.routes().is_empty();
    catalog.merge(member_catalog);
    catalog = catalog
        .route(http::Method::GET, "/health")
        .route(http::Method::GET, "/ready")
        .route(http::Method::GET, "/metrics");
    if config.expose_docs {
        catalog = catalog
            .route(http::Method::GET, "/docs")
            .route(http::Method::GET, "/openapi.json");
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
    if messaging_enabled {
        openapi_docs = crate::openapi::document_messaging_routes(openapi_docs);
    }
    if integrations_enabled {
        openapi_docs = crate::openapi::document_integrations_routes(openapi_docs);
    }
    openapi_docs = crate::openapi::document_ai_admin_routes(openapi_docs);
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
    let business_resources: Vec<AdminResourceSpec> = resources
        .iter()
        .filter(|spec| {
            matches!(
                spec.owner_id.as_str(),
                "forge.module.orders"
                    | "forge.module.crm"
                    | "forge.module.mall"
                    | "forge.module.distribution"
                    | "forge.module.affiliate"
            )
        })
        .cloned()
        .collect();
    openapi_docs = crate::openapi::document_admin_specs_crud(openapi_docs, &business_resources);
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
    let public = public_routes.layer(axum::middleware::from_fn({
        let login_limit = login_limit.clone();
        move |req, next| {
            let login_limit = login_limit.clone();
            async move { rate_limit_middleware(login_limit, req, next).await }
        }
    }));
    let idempotency: Arc<dyn IdempotencyStore> = Arc::new(PgIdempotencyStore::new(db.clone()));
    let protected = protected_routes
        .layer(axum::middleware::from_fn({
            let idempotency = idempotency.clone();
            move |req, next| {
                let idempotency = idempotency.clone();
                async move { idempotency_middleware(idempotency, req, next).await }
            }
        }))
        .layer(auth_session_required(auth));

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
        cors = cors.allow_origins(config.member_cors_origins.clone());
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
        .merge(member)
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
        .layer(axum::middleware::from_fn(|req, next| async move {
            timeout_middleware(Duration::from_secs(30), req, next).await
        }));

    // Fail closed on named-route catalog / public URL shape (no request-time locator).
    let mut urls = UrlGenerator::try_from_catalog(&catalog)
        .map_err(|e| format!("named route URL map: {e}"))?;
    if let Some(base) = config.public_url.as_deref() {
        urls = urls
            .with_base(base)
            .map_err(|e| format!("FORGE_PUBLIC_URL: {e}"))?;
    }
    let _urls = urls;

    Ok(HttpBundle { router: api })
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
    Query(query): Query<crate::http::MetricsQuery>,
) -> Result<Response, forge_web_axum::WebError> {
    if let Some(expected) = &state.metrics_token {
        if query.token.as_deref() != Some(expected.as_str()) {
            return Err(forge_web_axum::WebError::Unauthorized(
                "metrics token required".into(),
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
