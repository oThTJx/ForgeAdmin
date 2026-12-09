//! OpenAPI route docs for host product surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::protected;

/// Integrations vault Admin routes.
pub fn document_integrations_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/integrations",
            protected(
                "listIntegrations",
                "List integration providers",
                "integrations",
                "integrations.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/integrations/{provider_key}",
            protected(
                "getIntegration",
                "Get one integration provider",
                "integrations",
                "integrations.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/integrations/{provider_key}",
            protected(
                "putIntegration",
                "Upsert integration provider",
                "integrations",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/integrations/{provider_key}/disable",
            protected(
                "disableIntegration",
                "Disable integration provider",
                "integrations",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/integrations/{provider_key}/test",
            protected(
                "testIntegration",
                "Probe integration provider",
                "integrations",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
}
