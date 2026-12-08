//! Type-erased auth surface shared into Axum state (ADR-015 / ADR-025).
//!
//! Handlers / `CurrentUser` depend on `Arc<dyn AuthGateway>` so Memory and
//! Postgres-backed `AuthService` share one Tower/Axum path.

use crate::error::AuthResult;
use crate::service::AuthService;
use crate::session::{SessionRecord, SessionStore};
use crate::user::{UserAccount, UserDirectory};
use forge_kernel::core::Identity;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub type AuthFuture<'a, T> = Pin<Box<dyn Future<Output = AuthResult<T>> + Send + 'a>>;

pub trait AuthGateway: Send + Sync {
    fn login<'a>(&'a self, username: &'a str, password: &'a str) -> AuthFuture<'a, SessionRecord>;

    fn login_with_entry<'a>(
        &'a self,
        username: &'a str,
        password: &'a str,
        entry_id: Option<&'a str>,
    ) -> AuthFuture<'a, SessionRecord>;

    /// Lockout-aware login with a trusted client IP (socket peer).
    fn login_with_context<'a>(
        &'a self,
        username: &'a str,
        password: &'a str,
        entry_id: Option<&'a str>,
        client_ip: Option<&'a str>,
    ) -> AuthFuture<'a, SessionRecord>;

    fn authenticate<'a>(
        &'a self,
        session_id: &'a str,
    ) -> AuthFuture<'a, (SessionRecord, UserAccount, Identity)>;

    fn logout<'a>(&'a self, session_id: &'a str) -> AuthFuture<'a, ()>;
}

impl<U, S> AuthGateway for AuthService<U, S>
where
    U: UserDirectory + 'static,
    S: SessionStore + 'static,
{
    fn login<'a>(&'a self, username: &'a str, password: &'a str) -> AuthFuture<'a, SessionRecord> {
        Box::pin(AuthService::login(self, username, password))
    }

    fn login_with_entry<'a>(
        &'a self,
        username: &'a str,
        password: &'a str,
        entry_id: Option<&'a str>,
    ) -> AuthFuture<'a, SessionRecord> {
        Box::pin(AuthService::login_with_entry(
            self, username, password, entry_id,
        ))
    }

    fn login_with_context<'a>(
        &'a self,
        username: &'a str,
        password: &'a str,
        entry_id: Option<&'a str>,
        client_ip: Option<&'a str>,
    ) -> AuthFuture<'a, SessionRecord> {
        Box::pin(AuthService::login_with_context(
            self, username, password, entry_id, client_ip,
        ))
    }

    fn authenticate<'a>(
        &'a self,
        session_id: &'a str,
    ) -> AuthFuture<'a, (SessionRecord, UserAccount, Identity)> {
        Box::pin(AuthService::authenticate(self, session_id))
    }

    fn logout<'a>(&'a self, session_id: &'a str) -> AuthFuture<'a, ()> {
        Box::pin(AuthService::logout(self, session_id))
    }
}

/// Type-erased auth handle shared into Axum state / host wiring.
pub type SharedAuth = Arc<dyn AuthGateway>;

pub fn shared_auth<U, S>(auth: AuthService<U, S>) -> SharedAuth
where
    U: UserDirectory + 'static,
    S: SessionStore + 'static,
{
    Arc::new(auth) as SharedAuth
}
