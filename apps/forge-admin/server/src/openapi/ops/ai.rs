//! OpenAPI route docs for unified AI Module Admin surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::protected;

/// AI Module Admin routes (`forge.module.ai`).
///
/// Must stay aligned with `forge_module_ai::routes::protected_routes` catalog.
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
            "/admin/ai/presets",
            protected(
                "listAiPresets",
                "List AI provider presets",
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
            Method::POST,
            "/admin/ai/connections",
            protected(
                "createAiConnection",
                "Create an AI provider connection",
                "ai",
                "ai.connection.write",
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
            Method::DELETE,
            "/admin/ai/connections/{id}",
            protected(
                "deleteAiConnection",
                "Delete an AI provider connection",
                "ai",
                "ai.connection.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/ai/connections/{id}/test",
            protected(
                "testAiConnection",
                "Test an AI provider connection",
                "ai",
                "ai.test",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/ai/connections/{id}/discover-models",
            protected(
                "discoverAiConnectionModels",
                "Live OpenAI-compatible /models probe for a connection",
                "ai",
                "ai.model.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/ai/connections/{id}/credentials",
            protected(
                "listAiCredentials",
                "List credentials for an AI connection",
                "ai",
                "ai.connection.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/ai/connections/{id}/credentials",
            protected(
                "upsertAiCredential",
                "Create or update a credential for an AI connection",
                "ai",
                "ai.connection.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/ai/connections/{id}/credentials/{credential_id}",
            protected(
                "deleteAiCredential",
                "Delete a credential for an AI connection",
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
            Method::POST,
            "/admin/ai/models",
            protected(
                "createAiModel",
                "Create an AI model deployment",
                "ai",
                "ai.model.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/ai/models",
            protected(
                "upsertAiModel",
                "Create or update an AI model deployment",
                "ai",
                "ai.model.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/ai/models/{id}",
            protected(
                "deleteAiModel",
                "Delete an AI model deployment",
                "ai",
                "ai.model.write",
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
            Method::POST,
            "/admin/ai/routes",
            protected(
                "createAiRoute",
                "Create an AI route definition",
                "ai",
                "ai.route.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/ai/routes/{key}",
            protected(
                "upsertAiRoute",
                "Create or update an AI route definition",
                "ai",
                "ai.route.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/ai/routes/{key}",
            protected(
                "deleteAiRoute",
                "Delete an AI route definition",
                "ai",
                "ai.route.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/ai/routes/{key}/resolve",
            protected(
                "resolveAiRoute",
                "Resolve an AI route to a concrete model",
                "ai",
                "ai.route.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/ai/rate-limit-policies",
            protected(
                "listAiRateLimitPolicies",
                "List AI rate-limit policies",
                "ai",
                "ai.rate_limit.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/ai/rate-limit-policies",
            protected(
                "createAiRateLimitPolicy",
                "Create an AI rate-limit policy",
                "ai",
                "ai.rate_limit.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/ai/rate-limit-policies/{id}",
            protected(
                "upsertAiRateLimitPolicy",
                "Create or update an AI rate-limit policy",
                "ai",
                "ai.rate_limit.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/ai/rate-limit-policies/{id}",
            protected(
                "deleteAiRateLimitPolicy",
                "Delete an AI rate-limit policy",
                "ai",
                "ai.rate_limit.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/ai/budget-policies",
            protected(
                "listAiBudgetPolicies",
                "List AI budget policies",
                "ai",
                "ai.budget.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/ai/budget-policies",
            protected(
                "createAiBudgetPolicy",
                "Create an AI budget policy",
                "ai",
                "ai.budget.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/ai/budget-policies/{id}",
            protected(
                "upsertAiBudgetPolicy",
                "Create or update an AI budget policy",
                "ai",
                "ai.budget.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/ai/budget-policies/{id}",
            protected(
                "deleteAiBudgetPolicy",
                "Delete an AI budget policy",
                "ai",
                "ai.budget.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/ai/budget-status",
            protected(
                "listAiBudgetStatus",
                "Budget window pressure, projection and crossed thresholds",
                "ai",
                "ai.budget.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/ai/budget-alerts",
            protected(
                "listAiBudgetAlerts",
                "Persisted budget threshold alert events",
                "ai",
                "ai.budget.read",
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
            Method::POST,
            "/admin/ai/prompts",
            protected(
                "upsertAiPrompt",
                "Create or update an AI prompt catalog entry",
                "ai",
                "ai.prompt.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/ai/prompts/{key}",
            protected(
                "deleteAiPrompt",
                "Delete an unbound AI prompt and its versions",
                "ai",
                "ai.prompt.write",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/ai/prompts/{key}/versions/{version}/publish",
            protected(
                "publishAiPromptVersion",
                "Publish an AI prompt version",
                "ai",
                "ai.prompt.publish",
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
