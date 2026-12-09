//! OpenAPI route docs for unified AI Module Admin surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::protected;

/// AI Module Admin routes (`forge.module.ai`).
pub fn document_ai_admin_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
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
