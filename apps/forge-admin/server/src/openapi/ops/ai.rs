//! OpenAPI route docs for host product surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::protected;

/// Admin AI policy (providers / models / purpose routing).
pub fn document_ai_policy_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/ai/policy",
            protected(
                "getAiPolicy",
                "Get effective AI policy",
                "ai",
                "integrations.ai.access",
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
                "integrations.ai.access",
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
