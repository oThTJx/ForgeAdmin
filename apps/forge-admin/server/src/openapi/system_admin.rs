//! System admin operations split out of `auth.rs` (ADR-024 openapi budget).

use forge_web_axum::OpenApiBuilder;
use http::Method;

use super::common::protected;

pub fn document_system_admin_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/role-templates",
            protected(
                "listRoleTemplates",
                "List platform role templates",
                "system",
                "system.role.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/role-templates",
            protected(
                "saveRoleTemplate",
                "Create a platform role template",
                "system",
                "system.role.update",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/role-templates/{id}",
            protected(
                "updateRoleTemplate",
                "Update a platform role template",
                "system",
                "system.role.update",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/role-templates/{id}",
            protected(
                "deleteRoleTemplate",
                "Delete a platform role template",
                "system",
                "system.role.delete",
            )
            .json_response("200", "OkEnvelope"),
        )
}
