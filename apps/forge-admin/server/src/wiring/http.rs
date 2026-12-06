//! Router assembly, OpenAPI document, URL generator.

use crate::config::AppConfig;
use crate::openapi_catalog;
use forge_admin_runtime::AdminResourceSpec;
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

/// Owners whose CRUD OpenAPI is emitted from Contribution specs (not dual-defined).
fn openapi_business_specs(resources: &[AdminResourceSpec]) -> Vec<AdminResourceSpec> {
    const OWNERS: &[&str] = &[
        "forge.module.orders",
        "forge.module.crm",
        "forge.module.mall",
        "forge.module.distribution",
        "forge.module.affiliate",
    ];
    resources
        .iter()
        .filter(|spec| OWNERS.iter().any(|o| *o == spec.owner_id))
        .cloned()
        .collect()
}

pub fn assemble(
    config: &AppConfig,
    db: &PgDatabase,
    public_routes: Router,
    protected_routes: Router,
    realtime_hub: forge_module_messaging::SharedRealtimeHub,
    // When false, omit messaging OpenAPI ops so `build_checked` matches routes.
    messaging_enabled: bool,
    // Admin resources from Module contributions (OpenAPI CRUD for business owners).
    contributed_resources: &[AdminResourceSpec],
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
    let protected = protected
        .named(
            "host.mcp",
            Method::POST,
            "/mcp",
            forge_web::HandlerFnBody::new(crate::http::mcp_http),
        )
        .named(
            "host.mcp.tools",
            Method::GET,
            "/admin/mcp/tools",
            forge_web::HandlerFn::new(crate::http::mcp_tools),
        )
        .named(
            "host.mcp.audit",
            Method::GET,
            "/admin/mcp/audit",
            forge_web::HandlerFn::new(crate::http::mcp_audit),
        );
    #[cfg(feature = "assistant")]
    let protected = protected
        .named(
            "host.assistant.chat",
            Method::POST,
            "/admin/assistant/chat",
            forge_web::HandlerFnBody::new(crate::http::assistant_chat),
        )
        .named(
            "host.kb.status",
            Method::GET,
            "/admin/kb/status",
            forge_web::HandlerFn::new(crate::http::kb_status),
        )
        .named(
            "host.kb.rebuild",
            Method::POST,
            "/admin/kb/rebuild",
            forge_web::HandlerFn::new(crate::http::kb_rebuild),
        )
        .named(
            "host.kb.search",
            Method::GET,
            "/admin/kb/search",
            forge_web::HandlerFn::new(crate::http::kb_search),
        );
    #[cfg(feature = "agent-run")]
    let protected = protected
        .named(
            "host.runs.list",
            Method::GET,
            "/admin/runs",
            forge_web::HandlerFn::new(crate::http::list_runs),
        )
        .named(
            "host.runs.kinds",
            Method::GET,
            "/admin/runs/kinds",
            forge_web::HandlerFn::new(crate::http::list_run_kinds),
        )
        .named(
            "host.runs.start",
            Method::POST,
            "/admin/runs",
            forge_web::HandlerFnBody::new(crate::http::start_run),
        )
        .named(
            "host.runs.get",
            Method::GET,
            "/admin/runs/{id}",
            forge_web::HandlerFn::new(crate::http::get_run),
        )
        .named(
            "host.runs.steps",
            Method::GET,
            "/admin/runs/{id}/steps",
            forge_web::HandlerFn::new(crate::http::get_run_steps),
        )
        .named(
            "host.runs.artifacts",
            Method::GET,
            "/admin/runs/{id}/artifacts",
            forge_web::HandlerFn::new(crate::http::get_run_artifacts),
        )
        .named(
            "host.runs.review",
            Method::POST,
            "/admin/runs/{id}/review",
            forge_web::HandlerFnBody::new(crate::http::review_run),
        )
        .named(
            "host.runs.restart",
            Method::POST,
            "/admin/runs/{id}/restart",
            forge_web::HandlerFn::new(crate::http::restart_run),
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
        let business = openapi_business_specs(contributed_resources);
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
