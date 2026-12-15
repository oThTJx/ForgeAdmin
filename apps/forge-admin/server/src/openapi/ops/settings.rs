//! OpenAPI route docs for the typed settings surface.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::protected;

pub fn document_settings_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/settings",
            protected(
                "listSettings",
                "List registered typed settings and effective values",
                "settings",
                "settings.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/settings/{key}",
            protected(
                "updateSetting",
                "Update one typed setting (deployment or tenant scope)",
                "settings",
                "settings.deployment.write",
            )
            .json_response("200", "RecordEnvelope"),
        )
}
