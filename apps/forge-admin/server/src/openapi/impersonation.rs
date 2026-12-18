//! OpenAPI docs for support impersonation (kept out of the auth shard so the
//! ADR-024 per-file soft budget stays under 800 lines).

use forge_web_axum::OpenApiBuilder;
use http::Method;

use super::common::protected;

pub fn document_impersonation_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::POST,
            "/admin/impersonation",
            protected(
                "startImpersonation",
                "Start a support impersonation session (platform administrators only)",
                "system",
                "impersonation.start",
            )
            .description(
                "Requires a reason and ticket, defaults to read-only, and expires within one hour. \
                 The audit entry is written before the session is created.",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/impersonation",
            protected(
                "endImpersonation",
                "End the impersonation session and return to the control shell",
                "system",
                "impersonation.end",
            )
            .json_response("200", "RecordEnvelope"),
        )
}
