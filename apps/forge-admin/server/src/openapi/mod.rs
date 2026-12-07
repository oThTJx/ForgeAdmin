//! Deeper OpenAPI schemas + shared operation helpers (STANDARDS / ROADMAP S4).

mod admin_crud;
mod auth;
mod common;
mod ops;

pub use admin_crud::{
    collect_host_admin_resources, collect_host_ui_slots, document_admin_specs_crud,
    document_resource_crud, with_product_schemas,
};
pub use auth::document_system_routes;
pub use common::record_schema_from_spec;
#[cfg(feature = "member")]
pub use ops::document_member_routes;
pub use ops::{
    document_ai_policy_routes, document_host_ops, document_integrations_routes,
    document_messaging_routes, document_storage_routes, document_task_routes,
};

#[cfg(test)]
mod tests {
    use super::*;
    use forge_admin_runtime::{mount_resource_crud, PermissionPolicy};
    use forge_kernel::module::ModuleAppBuilder;
    use forge_module_storage::StorageModule;
    use forge_module_system::SystemModule;
    use forge_module_task::TaskModule;
    use forge_web::{
        HandlerFn, Json, OpenApiBuilder, OpenApiInfo, PublicRouterContribution, Router,
        RouterContribution,
    };
    use serde_json::json;

    async fn ok() -> Json<serde_json::Value> {
        Json(json!({ "ok": true }))
    }

    fn module_routers() -> (Router, Router) {
        let mut app = ModuleAppBuilder::new()
            .module(SystemModule)
            .module(TaskModule)
            .module(StorageModule)
            .build()
            .expect("module routers");
        let public = app
            .contributions_mut()
            .take::<PublicRouterContribution>()
            .unwrap_or_default()
            .router;
        let protected = app
            .contributions_mut()
            .take::<RouterContribution>()
            .unwrap_or_default()
            .router;
        (public, protected)
    }

    fn messaging_route_stubs() -> Router {
        Router::new()
            .get("/admin/messaging/inbox", HandlerFn::new(ok))
            .post("/admin/messaging/inbox/read", HandlerFn::new(ok))
            .post("/admin/messaging/inbox/unread", HandlerFn::new(ok))
            .post("/admin/messaging/inbox/assign", HandlerFn::new(ok))
            .post("/admin/messaging/inbox/read-all", HandlerFn::new(ok))
            .get("/admin/messaging/channels", HandlerFn::new(ok))
            .get("/admin/messaging/suppressions", HandlerFn::new(ok))
            .post("/admin/messaging/suppressions", HandlerFn::new(ok))
            .post(
                "/admin/messaging/suppressions/{id}/delete",
                HandlerFn::new(ok),
            )
            .get("/admin/messaging/campaigns", HandlerFn::new(ok))
            .post("/admin/messaging/campaigns", HandlerFn::new(ok))
            .get("/admin/messaging/campaigns/{id}", HandlerFn::new(ok))
            .post("/admin/messaging/campaigns/preview", HandlerFn::new(ok))
            .post("/admin/messaging/campaigns/send", HandlerFn::new(ok))
            .post("/admin/messaging/campaigns/{id}/cancel", HandlerFn::new(ok))
            .get("/admin/messaging/deliveries", HandlerFn::new(ok))
            .get("/admin/messaging/deliveries/export", HandlerFn::new(ok))
            .post("/admin/messaging/notify", HandlerFn::new(ok))
    }

    fn integrations_route_stubs() -> Router {
        Router::new()
            .get("/admin/integrations", HandlerFn::new(ok))
            .get("/admin/integrations/{provider_key}", HandlerFn::new(ok))
            .put("/admin/integrations/{provider_key}", HandlerFn::new(ok))
            .post(
                "/admin/integrations/{provider_key}/disable",
                HandlerFn::new(ok),
            )
            .post(
                "/admin/integrations/{provider_key}/test",
                HandlerFn::new(ok),
            )
            .get("/admin/payment-events", HandlerFn::new(ok))
            .get(
                "/admin/payment-events/{provider}/{event_id}",
                HandlerFn::new(ok),
            )
            .post(
                "/admin/payment-events/{provider}/{event_id}/redrive",
                HandlerFn::new(ok),
            )
            .post("/webhooks/payment/wechat_pay", HandlerFn::new(ok))
            .post("/webhooks/payment/alipay", HandlerFn::new(ok))
            .get("/webhooks/payment/{provider}", HandlerFn::new(ok))
            .post("/member/payments/intent", HandlerFn::new(ok))
    }

    fn ai_policy_route_stubs() -> Router {
        Router::new()
            .get("/admin/ai/policy", HandlerFn::new(ok))
            .put("/admin/ai/providers", HandlerFn::new(ok))
            .put("/admin/ai/models", HandlerFn::new(ok))
            .put("/admin/ai/routing", HandlerFn::new(ok))
            .post("/admin/ai/resolve", HandlerFn::new(ok))
            .post("/admin/ai/reset", HandlerFn::new(ok))
            .post("/admin/ai/providers/{id}/test", HandlerFn::new(ok))
    }

    #[cfg(feature = "member")]
    fn member_route_stubs() -> (Router, Router) {
        let public = Router::new()
            .get("/member/auth/me", HandlerFn::new(ok))
            .post("/member/auth/logout", HandlerFn::new(ok))
            .post("/member/auth/profile", HandlerFn::new(ok))
            .post("/member/auth/sms/send", HandlerFn::new(ok))
            .post("/member/auth/sms/login", HandlerFn::new(ok))
            .post("/member/auth/wechat/mnp/login", HandlerFn::new(ok))
            .post("/member/auth/wechat/oa/login", HandlerFn::new(ok))
            .post("/member/auth/bind/mobile", HandlerFn::new(ok))
            .get("/member/auth/oauth/{provider}/start", HandlerFn::new(ok))
            .post("/member/auth/oauth/{provider}/callback", HandlerFn::new(ok));
        let protected = Router::new()
            .get("/admin/members", HandlerFn::new(ok))
            .get("/admin/members/{id}", HandlerFn::new(ok))
            .post("/admin/members/{id}/disable", HandlerFn::new(ok))
            .post("/admin/members/{id}/enable", HandlerFn::new(ok))
            .post("/admin/members/{id}/revoke-sessions", HandlerFn::new(ok));
        (public, protected)
    }

    fn host_ops(expose_docs: bool) -> Router {
        let mut api = Router::new()
            .get("/health", HandlerFn::new(ok))
            .get("/ready", HandlerFn::new(ok))
            .get("/metrics", HandlerFn::new(ok))
            .get("/realtime/ws", HandlerFn::new(ok))
            .nest("", messaging_route_stubs())
            .nest("", integrations_route_stubs())
            .nest("", ai_policy_route_stubs());
        #[cfg(feature = "member")]
        {
            let (member_public, member_protected) = member_route_stubs();
            api = api.nest("", member_public).nest("", member_protected);
        }
        if expose_docs {
            api = api.get("/docs", HandlerFn::new(ok));
        }
        #[cfg(feature = "mcp-http")]
        {
            api = api
                .post("/mcp", HandlerFn::new(ok))
                .get("/admin/mcp/tools", HandlerFn::new(ok))
                .get("/admin/mcp/audit", HandlerFn::new(ok));
        }
        #[cfg(feature = "assistant")]
        {
            api = api
                .post("/admin/assistant/chat", HandlerFn::new(ok))
                .get("/admin/kb/status", HandlerFn::new(ok))
                .post("/admin/kb/rebuild", HandlerFn::new(ok))
                .get("/admin/kb/search", HandlerFn::new(ok))
                .post("/assistant/chat", HandlerFn::new(ok))
                .post("/assistant/escalate", HandlerFn::new(ok));
        }
        #[cfg(feature = "agent-run")]
        {
            api = api
                .get("/admin/runs", HandlerFn::new(ok))
                .get("/admin/runs/kinds", HandlerFn::new(ok))
                .post("/admin/runs", HandlerFn::new(ok))
                .get("/admin/runs/{id}", HandlerFn::new(ok))
                .get("/admin/runs/{id}/steps", HandlerFn::new(ok))
                .get("/admin/runs/{id}/artifacts", HandlerFn::new(ok))
                .post("/admin/runs/{id}/review", HandlerFn::new(ok))
                .post("/admin/runs/{id}/restart", HandlerFn::new(ok));
        }
        api
    }

    fn assemble_api(expose_docs: bool) -> Router {
        let (public_routes, protected_routes) = module_routers();
        let mut api = host_ops(expose_docs)
            .nest("", public_routes)
            .nest("", protected_routes);
        #[cfg(feature = "orders")]
        {
            api = api.merge(mount_resource_crud::<PermissionPolicy>(
                "/admin/orders",
                "orders",
            ));
        }
        #[cfg(feature = "crm")]
        {
            api = api
                .merge(mount_resource_crud::<PermissionPolicy>(
                    "/admin/customers",
                    "customers",
                ))
                .merge(mount_resource_crud::<PermissionPolicy>(
                    "/admin/contacts",
                    "contacts",
                ))
                .merge(mount_resource_crud::<PermissionPolicy>(
                    "/admin/opportunities",
                    "opportunities",
                ))
                .merge(mount_resource_crud::<PermissionPolicy>(
                    "/admin/activities",
                    "activities",
                ))
                .merge(mount_resource_crud::<PermissionPolicy>(
                    "/admin/products",
                    "products",
                ));
        }
        #[cfg(feature = "module-distribution")]
        {
            api = api.merge(mount_resource_crud::<PermissionPolicy>(
                forge_module_distribution::ADMIN_ROUTE_PREFIX,
                forge_module_distribution::RESOURCE_ID,
            ));
        }
        #[cfg(feature = "module-mall")]
        {
            api = api.merge(mount_resource_crud::<PermissionPolicy>(
                forge_module_mall::ADMIN_ROUTE_PREFIX,
                forge_module_mall::RESOURCE_ID,
            ));
        }
        #[cfg(feature = "module-affiliate")]
        {
            api = api.merge(mount_resource_crud::<PermissionPolicy>(
                forge_module_affiliate::ADMIN_ROUTE_PREFIX,
                forge_module_affiliate::RESOURCE_ID,
            ));
        }
        api
    }

    fn is_harvested_crud_owner(owner_id: &str) -> bool {
        matches!(
            owner_id,
            "forge.module.orders"
                | "forge.module.crm"
                | "forge.module.mall"
                | "forge.module.distribution"
                | "forge.module.affiliate"
        )
    }

    fn harvested_business_specs() -> Vec<forge_admin_runtime::AdminResourceSpec> {
        collect_host_admin_resources()
            .into_iter()
            .filter(|spec| is_harvested_crud_owner(&spec.owner_id))
            .collect()
    }

    /// Hand-authored shards only (auth / ops / messaging / …). No Contribution harvest.
    fn hand_catalog(expose_docs: bool) -> OpenApiBuilder {
        let mut docs = with_product_schemas(
            OpenApiBuilder::new(OpenApiInfo::new("forge-admin", "0.1.0"))
                .with_bearer_auth()
                .with_error_envelope(),
        );
        docs = document_host_ops(docs, expose_docs);
        docs = document_system_routes(docs);
        docs = document_messaging_routes(docs);
        docs = document_integrations_routes(docs);
        docs = document_ai_policy_routes(docs);
        #[cfg(feature = "member")]
        {
            docs = document_member_routes(docs);
        }
        docs = document_task_routes(docs);
        docs = document_storage_routes(docs);
        docs
    }

    fn catalog(expose_docs: bool) -> OpenApiBuilder {
        document_admin_specs_crud(hand_catalog(expose_docs), &harvested_business_specs())
    }

    #[test]
    fn build_checked_matches_default_product_routes() {
        let api = assemble_api(true);
        catalog(true)
            .build_checked(&api)
            .expect("openapi must cover every assembled route");
    }

    #[test]
    fn build_checked_omits_docs_when_disabled() {
        let api = assemble_api(false);
        catalog(false)
            .build_checked(&api)
            .expect("openapi without /docs");
    }

    #[test]
    fn openapi_has_no_hand_duplicate_for_harvested_resource_list_paths() {
        let api = assemble_api(true);
        let harvested = harvested_business_specs();
        assert!(
            !harvested.is_empty(),
            "expected at least one harvested business AdminResourceSpec"
        );

        // Hand shards alone must leave Contribution-harvested CRUD undocumented.
        // If a hand block duplicated those paths, this would succeed (or miss a
        // different resource) and the assertion below would fail.
        let err = hand_catalog(true)
            .build_checked(&api)
            .expect_err("hand OpenAPI must not fully cover harvested CRUD routes");
        let msg = err.to_string();
        assert!(
            harvested.iter().any(|spec| {
                let path = format!("/admin/{}", spec.id);
                msg.contains(&path)
            }),
            "expected MissingOperation naming a harvested list path, got: {msg}"
        );

        catalog(true)
            .build_checked(&api)
            .expect("hand + Contribution harvest must cover every assembled route");
    }
}
