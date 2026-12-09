//! OpenAPI route docs for host AI Admin surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::protected;

/// Legacy Purpose-policy Admin routes (compiled out when `module-ai` owns `/admin/ai/*`).
#[cfg(not(feature = "module-ai"))]
pub fn document_ai_policy_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/ai/policy",
            protected(
                "getAiPolicy",
                "Get effective AI policy",
                "ai",
                "ai.connection.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/ai/providers",
            protected(
                "putAiProviders",
                "Replace AI providers",
                "ai",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/ai/models",
            protected(
                "putAiModels",
                "Replace AI model catalog",
                "ai",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/ai/routing",
            protected(
                "putAiRouting",
                "Update AI purpose routing",
                "ai",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/ai/resolve",
            protected(
                "resolveAiPurpose",
                "Preview purpose → model resolution",
                "ai",
                "ai.connection.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/ai/reset",
            protected(
                "resetAiPolicy",
                "Clear AI overlay and restore profile",
                "ai",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/ai/providers/{id}/test",
            protected(
                "testAiProvider",
                "Probe AI provider credentials",
                "ai",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
}

/// Unified AI Module Admin routes (`forge.module.ai`).
#[cfg(feature = "module-ai")]
pub fn document_ai_policy_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/ai/overview",
            protected(
                "getAiOverview",
                "AI control-plane overview",
                "ai",
                "ai.connection.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/ai/connections",
            protected(
                "listAiConnections",
                "List AI provider connections",
                "ai",
                "ai.connection.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/ai/connections",
            protected(
                "upsertAiConnection",
                "Create or update an AI provider connection",
                "ai",
                "ai.connection.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/ai/models",
            protected(
                "listAiModels",
                "List AI model deployments",
                "ai",
                "ai.model.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/ai/routes",
            protected(
                "listAiRoutes",
                "List AI route definitions",
                "ai",
                "ai.route.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/ai/prompts",
            protected(
                "listAiPrompts",
                "List AI prompt catalog entries",
                "ai",
                "ai.prompt.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/ai/invocations",
            protected(
                "listAiInvocations",
                "List AI invocation records",
                "ai",
                "ai.invocation.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/ai/usage",
            protected(
                "listAiUsage",
                "List AI usage aggregates",
                "ai",
                "ai.usage.read",
            )
            .json_response("200", "OkEnvelope"),
        )
}
