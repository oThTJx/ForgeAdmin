//! OpenAPI docs for SCIM user provisioning (W7-5b).

use forge_web_axum::OpenApiBuilder;
use http::Method;

use super::common::protected;

pub fn document_scim_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder.operation(
        Method::POST,
        "/admin/scim/Users",
        protected(
            "scimUpsertUser",
            "Idempotent SCIM user provisioning",
            "system",
            "platform.users.invite",
        )
        .json_request("RecordEnvelope")
        .json_response("200", "RecordEnvelope"),
    )
}
