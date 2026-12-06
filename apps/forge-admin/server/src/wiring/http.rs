//! Router assembly, OpenAPI document, URL generator.

use crate::config::AppConfig;
use crate::openapi_catalog;
use forge_auth::AuthSessionMiddleware;
use forge_data_postgres::PgDatabase;
use forge_module_system::PgIdempotencyStore;
use forge_web::{
    AccessLogMiddleware, CorsMiddleware, HandlerFn, Method, OpenApiBuilder, OpenApiInfo,
    RateLimitMiddleware, RequestIdMiddleware, Router, SecurityHeadersMiddleware, TimeoutMiddleware,
    TracingAccessLog, UrlGenerator,
};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

pub struct HttpBundle {
    pub router: Router,
    pub openapi_value: Value,
    pub http_metrics: Arc<forge_web::Metrics>,
    pub urls: Arc<UrlGenerator>,
}

pub fn assemble(
    config: &AppConfig,
    db: &PgDatabase,
    public_routes: Router,
    protected_routes: Router,
    realtime_hub: forge_module_messaging::SharedRealtimeHub,
    // When false, omit messaging OpenAPI ops so `build_checked` matches routes.
    messaging_enabled: bool,
) -> Result<HttpBundle, String> {
    let trust_forwarded = config.trust_forwarded;
    let login_limit =
        RateLimitMiddleware::new(120, Duration::from_secs(60)).trust_forwarded(trust_forwarded);
    let login_routes = Router::new()
        .layer(Arc::new(login_limit))
        .merge(public_routes);
    let _hub_for_future_layers = realtime_hub;
    let protected = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .layer(Arc::new(forge_web::IdempotencyMiddleware::new(Arc::new(
            PgIdempotencyStore::new(db.clone()),
        ))))
        .named(
            "host.realtime.ws",
            Method::GET,
            "/realtime/ws",
            HandlerFn::new(crate::http::realtime_ws),
        )
        .named(
            "host.ai.policy",
            Method::GET,
            "/admin/ai/policy",
            HandlerFn::new(crate::http::ai_policy::get_policy),
        )
        .named(
            "host.ai.providers.put",
            Method::PUT,
            "/admin/ai/providers",
            forge_web::HandlerFnBody::new(crate::http::ai_policy::put_providers),
        )
        .named(
            "host.ai.models.put",
            Method::PUT,
            "/admin/ai/models",
            forge_web::HandlerFnBody::new(crate::http::ai_policy::put_models),
        )
        .named(
            "host.ai.routing.put",
            Method::PUT,
            "/admin/ai/routing",
            forge_web::HandlerFnBody::new(crate::http::ai_policy::put_routing),
        )
        .named(
            "host.ai.resolve",
            Method::POST,
            "/admin/ai/resolve",
            forge_web::HandlerFnBody::new(crate::http::ai_policy::resolve_purpose),
        )
        .named(
            "host.ai.reset",
            Method::POST,
            "/admin/ai/reset",
            HandlerFn::new(crate::http::ai_policy::reset_policy),
        )
        .named(
            "host.ai.providers.test",
            Method::POST,
            "/admin/ai/providers/{id}/test",
            HandlerFn::new(crate::http::ai_policy::test_provider),
        );
    #[cfg(feature = "mcp-http")]
    let protected = protected.named(
        "host.mcp",
        Method::POST,
        "/mcp",
        forge_web::HandlerFnBody::new(crate::http::mcp_http),
    );
    #[cfg(feature = "assistant")]
    let protected = protected.named(
        "host.assistant.chat",
        Method::POST,
        "/admin/assistant/chat",
        forge_web::HandlerFnBody::new(crate::http::assistant_chat),
    );
    #[cfg(feature = "agent-run")]
    let protected = protected
        .named(
            "host.runs.start",
            Method::POST,
            "/admin/runs",
            forge_web::HandlerFnBody::new(crate::http::start_run),
        )
        .named(
            "host.runs.review",
            Method::POST,
            "/admin/runs/{id}/review",
            forge_web::HandlerFnBody::new(crate::http::review_run),
        );
    // Customer assistant is public HTTP surface (customer session injected by host).
    #[cfg(feature = "assistant")]
    let login_routes = login_routes
        .named(
            "host.customer.assistant.chat",
            Method::POST,
            "/assistant/chat",
            forge_web::HandlerFnBody::new(crate::http::customer_assistant_chat),
        )
        .named(
            "host.customer.assistant.escalate",
            Method::POST,
            "/assistant/escalate",
            forge_web::HandlerFnBody::new(crate::http::customer_assistant_escalate),
        );
    let protected = protected.merge(protected_routes);

    let http_metrics = Arc::new(forge_web::Metrics::new());
    let mut cors = CorsMiddleware::new();
    if !config.member_cors_origins.is_empty() {
        cors = cors.allow_origins(config.member_cors_origins.clone());
    }
    let mut api = Router::new()
        .layer(Arc::new(AccessLogMiddleware::new(Arc::new(
            TracingAccessLog,
        ))))
        .layer(Arc::new(RequestIdMiddleware::new()))
        .layer(Arc::new(cors))
        .layer(Arc::new(SecurityHeadersMiddleware::new()))
        .layer(Arc::new(TimeoutMiddleware::new(Duration::from_secs(30))))
        .named(
            "host.health",
            Method::GET,
            "/health",
            HandlerFn::new(crate::http::health),
        )
        .named(
            "host.ready",
            Method::GET,
            "/ready",
            HandlerFn::new(crate::http::ready),
        )
        .named(
            "host.metrics",
            Method::GET,
            "/metrics",
            HandlerFn::new(crate::http::metrics),
        );
    if config.expose_docs {
        api = api.get("/docs", HandlerFn::new(crate::http::docs));
    }
    let api = api.nest("", login_routes).nest("", protected);

    #[cfg_attr(not(any(feature = "orders", feature = "crm")), allow(unused_mut))]
    let mut openapi_docs = openapi_catalog::with_product_schemas(
        OpenApiBuilder::new(
            OpenApiInfo::new("forge-admin", "0.1.0")
                .description("Forge Admin product host (Module / Bundle / Profile)"),
        )
        .with_bearer_auth()
        .with_error_envelope(),
    );
    openapi_docs = openapi_catalog::document_host_ops(openapi_docs, config.expose_docs);
    openapi_docs = openapi_catalog::document_system_routes(openapi_docs);
    if messaging_enabled {
        openapi_docs = openapi_catalog::document_messaging_routes(openapi_docs);
    }
    openapi_docs = openapi_catalog::document_integrations_routes(openapi_docs);
    openapi_docs = openapi_catalog::document_ai_policy_routes(openapi_docs);
    #[cfg(feature = "member")]
    {
        openapi_docs = openapi_catalog::document_member_routes(openapi_docs);
    }
    openapi_docs = openapi_catalog::document_task_routes(openapi_docs);
    openapi_docs = openapi_catalog::document_storage_routes(openapi_docs);
    {
        #[allow(unused_mut)] // pushed under `orders` / `crm`
        let mut business = Vec::new();
        #[cfg(feature = "orders")]
        business.push(forge_module_orders::resource_definition());
        #[cfg(feature = "crm")]
        business.extend(forge_module_crm::resource_definitions());
        openapi_docs = openapi_catalog::document_admin_specs_crud(openapi_docs, &business);
    }

    let openapi_value = openapi_docs
        .build_checked(&api)
        .map_err(|e| format!("openapi verified against assembled routes: {e}"))?;

    let router = if config.expose_docs {
        api.get("/openapi.json", HandlerFn::new(crate::http::openapi))
            .with_metrics(http_metrics.clone())
    } else {
        api.with_metrics(http_metrics.clone())
    };

    let mut urls =
        UrlGenerator::try_from_router(&router).map_err(|e| format!("named route URL map: {e}"))?;
    if let Some(base) = config.public_url.as_deref() {
        urls = urls
            .with_base(base)
            .map_err(|e| format!("FORGE_PUBLIC_URL: {e}"))?;
    }

    Ok(HttpBundle {
        router,
        openapi_value,
        http_metrics,
        urls: Arc::new(urls),
    })
}
