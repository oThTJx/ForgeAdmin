//! Enterprise auth surface status (Beta runtimes → Admin discoverability).

use axum::Json;
use forge_web_axum::WebError;
use serde_json::{json, Value};

/// GET /admin/security/status — what Admin UX / host wiring exposes today.
pub(super) async fn security_status() -> Result<Json<Value>, WebError> {
    Ok(Json(json!({
        "data": {
            "session": { "grade": "stable", "admin_ux": "wired", "notes": "HttpOnly forge_session + perm_version" },
            "captcha": { "grade": "stable", "admin_ux": "wired", "notes": "Login slider captcha" },
            "password_change": { "grade": "stable", "admin_ux": "wired", "notes": "Profile change-password" },
            "totp_mfa": {
                "grade": "beta",
                "admin_ux": "wired",
                "crate": "forge-auth::totp",
                "notes": "Enroll/confirm/disable + login challenge; recovery codes; Pg store"
            },
            "webauthn": {
                "grade": "beta",
                "admin_ux": "wired",
                "crate": "forge-auth::webauthn",
                "notes": "Profile list/revoke + loopback soft enroll; begin/finish API for live ceremonies; login assertion follows"
            },
            "api_keys": {
                "grade": "beta",
                "admin_ux": "wired",
                "crate": "forge-auth::api_key",
                "notes": "Issue requires scopes or inherit_permissions ack + optional TTL; forge_ Bearer maps scopes (empty = actor perms)"
            },
            "oidc": { "grade": "stable", "admin_ux": "adapter", "crate": "forge-auth-oidc" },
            "saml": { "grade": "experimental", "admin_ux": "adapter", "crate": "forge-auth-saml" },
            "docs": "docs/ops/ENTERPRISE-AUTH.md"
        }
    })))
}
