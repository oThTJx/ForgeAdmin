//! Auth store selection (Postgres vs Redis) behind shared traits.

use forge_auth::{
    shared_auth, AuthService, LoginAttemptStore, PasswordHasher, PgUserDirectory, SessionStore,
    SharedAuth,
};
use forge_module_system::{SharedInvalidation, SharedSessions};
use std::sync::Arc;
use std::time::Duration;

pub fn build_auth<S>(
    users: Arc<PgUserDirectory>,
    sessions: Arc<S>,
    hasher: Arc<dyn PasswordHasher>,
    ttl: Duration,
    attempts: Arc<dyn LoginAttemptStore>,
) -> (SharedAuth, SharedInvalidation, SharedSessions)
where
    S: SessionStore + Clone + 'static,
{
    let svc = AuthService::new(users, sessions.clone())
        .with_hasher(hasher)
        .with_login_attempts(attempts)
        .with_session_ttl(ttl);
    let invalidation: SharedInvalidation = Arc::new(svc.clone());
    let sessions: SharedSessions = sessions;
    (shared_auth(svc), invalidation, sessions)
}
