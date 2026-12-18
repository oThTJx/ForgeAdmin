//! API-key security routes for the platform console.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use super::common::protected;

/// API-key management operations (`/admin/security/api-keys`).
pub fn document_api_key_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/security/api-keys",
            protected(
                "listApiKeys",
                "List API keys for the current user",
                "system",
                "session",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/security/api-keys",
            protected(
                "issueApiKey",
                "Issue an API key (plaintext shown once)",
                "system",
                "session",
            )
            .json_request("ApiKeyIssueRequest")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/security/api-keys/{id}",
            protected("revokeApiKey", "Revoke an API key", "system", "session")
                .json_response("200", "OkEnvelope"),
        )
}
