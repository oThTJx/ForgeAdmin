//! Tenant lifecycle actions (`/admin/tenants/{id}/*`).

use forge_web_axum::OpenApiBuilder;
use http::Method;

use super::common::protected;

/// Lifecycle transitions a platform admin drives on an existing tenant.
pub fn document_tenant_lifecycle_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::POST,
            "/admin/tenants/{id}/transfer-owner",
            protected(
                "transferTenantOwner",
                "Transfer tenant ownership to another user",
                "system",
                "system.tenant.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/tenants/{id}/suspend",
            protected(
                "suspendTenant",
                "Suspend a tenant (blocks operator and member access)",
                "system",
                "system.tenant.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/tenants/{id}/resume",
            protected(
                "resumeTenant",
                "Resume a suspended tenant",
                "system",
                "system.tenant.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/tenants/{id}/request-delete",
            protected(
                "requestTenantDeletion",
                "Request tenant deletion (starts the grace period)",
                "system",
                "system.tenant.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/tenants/{id}/cancel-delete",
            protected(
                "cancelTenantDeletion",
                "Cancel a pending tenant deletion",
                "system",
                "system.tenant.access",
            )
            .json_response("200", "OkEnvelope"),
        )
}
