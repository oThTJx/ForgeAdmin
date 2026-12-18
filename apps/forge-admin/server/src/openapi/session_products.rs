//! Product session scope OpenAPI routes (`/admin/products/mine`, `/admin/session/product`).

use forge_web_axum::OpenApiBuilder;
use http::Method;

use super::common::protected;

/// Product picker / binding operations, merged before the auth chain.
pub fn document_product_session_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/products/mine",
            protected(
                "listMyProducts",
                "Products the current session may enter (session scope)",
                "system",
                "session",
            )
            .description(
                "Each card carries the stable `tenant_product_id` of the active instance; \
                 a product without an active instance is not offered.",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/session/product",
            protected(
                "bindSessionProduct",
                "Bind a granted product to the session (rotates the session token)",
                "system",
                "session",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/session/base",
            protected(
                "clearSessionProduct",
                "Leave the product shell and land on tenant_base (rotates the session token)",
                "system",
                "session",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
}
