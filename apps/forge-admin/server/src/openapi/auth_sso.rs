//! SSO callback routes (`/auth/oidc/callback`, `/auth/saml/callback`).

use forge_web_axum::OpenApiBuilder;
use http::Method;

use super::common::public_op;

/// Public SSO callbacks. The browser arrives with provider parameters and the
/// host answers with a redirect (OIDC) or a form-post result (SAML), so these
/// are public operations with no session requirement.
pub fn document_sso_callback_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/auth/oidc/callback",
            public_op(
                "authOidcCallback",
                "OIDC authorization-code callback",
                "auth",
            )
            .query_param("code", "Authorization code")
            .query_param("state", "Opaque state value"),
        )
        .operation(
            Method::POST,
            "/auth/saml/callback",
            public_op(
                "authSamlCallback",
                "SAML assertion consumer service",
                "auth",
            ),
        )
        .operation(
            Method::GET,
            "/auth/oidc/start",
            public_op(
                "authOidcStart",
                "Begin an OIDC login (redirects to the provider)",
                "auth",
            ),
        )
}
