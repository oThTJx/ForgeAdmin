//! OpenAPI route docs for the runtime product catalog (ADR-030 §4.5).

use crate::openapi::common::protected;
use forge_web_axum::OpenApiBuilder;
use http::Method;

pub fn document_product_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/product-catalog",
            protected(
                "listProductCatalog",
                "List products",
                "system",
                "system.product.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/product-catalog",
            protected(
                "createProduct",
                "Create a product",
                "system",
                "system.product.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/product-catalog/options",
            protected(
                "productOptions",
                "Product form options",
                "system",
                "system.product.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/product-catalog/{id}",
            protected(
                "updateProduct",
                "Update a product",
                "system",
                "system.product.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/product-catalog/{id}",
            protected(
                "deleteProduct",
                "Delete an unused product",
                "system",
                "system.product.update",
            )
            .json_response("200", "OkEnvelope"),
        )
}
