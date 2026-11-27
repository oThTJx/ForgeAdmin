//! Optional / required session middleware (ADR-020).
//!
//! When a Bearer token authenticates, stores [`AuthSession`] in extensions and
//! writes [`Identity`] onto `RequestEnv` so later layers / scoped services can
//! observe the principal (NOTES-WEB-INJECT #3).

use crate::gateway::AuthGateway;
use crate::session::SessionRecord;
use crate::user::UserAccount;
use forge_core::Identity;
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

/// Resolves Bearer → AuthGateway; optional or required.
pub struct AuthSessionMiddleware {
    required: bool,
}

impl AuthSessionMiddleware {
    /// Attach identity when Bearer is present and valid; missing/invalid → continue.
    pub fn optional() -> Self {
        Self { required: false }
    }

    /// Missing or invalid Bearer → 401.
    pub fn required() -> Self {
        Self { required: true }
    }
}

impl Middleware for AuthSessionMiddleware {
    fn call<'a>(&'a self, env: &'a mut RequestEnv, next: Next<'a>) -> MiddlewareFuture<'a> {
        Box::pin(async move {
            let has_auth_header = env.parts.headers.get(http::header::AUTHORIZATION).is_some();

            if !has_auth_header {
                if self.required {
                    return WebResponse::from_error(&WebError::Unauthorized(
                        "missing Authorization".into(),
                    ));
                }
                return next.run(env).await;
            }

            let token = match bearer_token(env) {
                Ok(t) => t,
                Err(e) => {
                    if self.required {
                        return WebResponse::from_error(&e);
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

fn bearer_token(env: &RequestEnv) -> Result<String, WebError> {
    let header = env
        .parts
        .headers
        .get(http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| WebError::Unauthorized("missing Authorization".into()))?;
    let token = header
        .strip_prefix("Bearer ")
        .ok_or_else(|| WebError::Unauthorized("expected Bearer token".into()))?
        .trim();
    if token.is_empty() {
        return Err(WebError::Unauthorized("empty token".into()));
    }
    Ok(token.to_string())
}
