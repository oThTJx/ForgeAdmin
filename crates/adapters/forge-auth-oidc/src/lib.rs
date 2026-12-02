//! OIDC authorization-code flow with PKCE (S256).
//!
//! Network transport is injected via [`TokenClient`] so unit tests can exercise
//! state / nonce / issuer / audience / expiry / PKCE validation without HTTP.

mod authorize;
mod callback;

pub use authorize::{
    code_challenge_s256, AuthorizationStart, OidcFlow, OidcProviderConfig, PendingAuthorization,
};
pub use callback::{
    verify_pkce_s256, Audience, IdTokenClaims, OidcClaims, OidcError, OidcResult, TokenClient,
    TokenExchangeRequest, TokenResponse,
};
