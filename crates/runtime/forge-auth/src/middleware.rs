//! Optional / required session middleware (ADR-020).
//!
//! When a Bearer token or `forge_session` cookie authenticates, stores
//! [`AuthSession`] in extensions and writes [`Identity`] onto `RequestEnv`.

use crate::cookie::session_token_from_cookie_header;
use crate::gateway::AuthGateway;
use crate::session::SessionRecord;
use crate::user::UserAccount;
use forge_kernel::core::Identity;
use forge_web::{
    FromRequestParts, Inject, Middleware, MiddlewareFuture, Next, RequestEnv, WebError, WebResponse,
};
use std::sync::Arc;

/// Authenticated session attached by [`AuthSessionMiddleware`].
#[derive(Debug, Clone)]
pub struct AuthSession {
    pub session: SessionRecord,
    pub user: UserAccount,
    pub identity: Identity,
}

/// Resolves Bearer / session cookie   AuthGateway; optional or required.
pub struct AuthSessionMiddleware {
    required: bool,
}

impl AuthSessionMiddleware {
    /// Attach identity when a credential is present and valid; missing/invalid   continue.
    pub fn optional() -> Self {
        Self { required: false }
    }

    /// Missing or invalid credential   401.
    pub fn required() -> Self {
        Self { required: true }
    }
}

impl Middleware for AuthSessionMiddleware {
    fn call<'a>(&'a self, env: &'a mut RequestEnv, next: Next<'a>) -> MiddlewareFuture<'a> {
        Box::pin(async move {
            let token = match session_credential(env) {
                Some(t) => t,
                None => {
                    if self.required {
                        return WebResponse::from_error(&WebError::Unauthorized(
                            "missing session".into(),
                        ));
                    }
                    return next.run(env).await;
                }
            };

            let auth = match Inject::<dyn AuthGateway>::from_parts(env).await {
                Ok(Inject(a)) => a,
                Err(e) => return WebResponse::from_error(&e),
            };

            match auth.authenticate(&token).await {
                Ok((session, user, identity)) => {
                    env.set_identity(identity.clone());
                    env.extensions.insert(AuthSession {
                        session,
                        user,
                        identity,
                    });
                    next.run(env).await
                }
                Err(e) => {
                    if self.required {
                        WebResponse::from_error(&WebError::from(e))
                    } else {
                        next.run(env).await
                    }
                }
            }
        })
    }
}

/// Convenience: wrap as `Arc<dyn Middleware>`.
pub fn auth_session_optional() -> Arc<dyn Middleware> {
    Arc::new(AuthSessionMiddleware::optional())
}

pub fn auth_session_required() -> Arc<dyn Middleware> {
    Arc::new(AuthSessionMiddleware::required())
}

/// Prefer `Authorization: Bearer`, fall back to `forge_session` cookie.
pub fn session_credential(env: &RequestEnv) -> Option<String> {
    session_credential_from_headers(&env.parts.headers)
}

pub fn session_credential_from_headers(headers: &http::HeaderMap) -> Option<String> {
    if let Some(header) = headers
        .get(http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(token) = header.strip_prefix("Bearer ") {
            let token = token.trim();
            if !token.is_empty() {
                return Some(token.to_string());
            }
        }
    }
    headers
        .get(http::header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(session_token_from_cookie_header)
}
