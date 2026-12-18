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
                "List registered typed settings for the current shell scope",
                "settings",
                "settings.access",
            )
            .description(
                "Scope follows the session shell: `deployment` (control), `tenant` (tenant_base) \
                 or `tenant_product` (product shell). Only entries of that scope are returned; \
                 there is no cross-scope fallback.",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/settings/{key}",
            protected(
                "updateSetting",
                "Update one typed setting for the current shell scope",
                "settings",
                "settings.access",
            )
            .description(
                "Scope follows the session shell: `deployment` (control), `tenant` (tenant_base) \
                 or `tenant_product` (product shell, pinned to the session instance). Writing \
                 requires `settings.deployment.write`, `settings.tenant.write` or \
                 `settings.product.write` respectively; a key whose registered scope differs \
                 from the shell is rejected with 403.",
            )
            .json_response("200", "RecordEnvelope"),
        )
}
