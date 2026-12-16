use crate::error::{AuthError, AuthResult};
use crate::login_attempts::{attempt_key, LoginAttemptStore};
use crate::password::{default_hasher, PasswordHasher};
use crate::session::{expiry_from_ttl, new_session_id, unix_now, SessionRecord, SessionStore};
use crate::user::{
    require_active, PrincipalState, SessionValidator, UserAccount, UserDirectory, UserStatus,
};
use forge_kernel::core::{permissions_grant, EntryId, Identity, SessionInvalidation};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

/// Default session lifetime for product builds.
pub const DEFAULT_SESSION_TTL: Duration = Duration::from_secs(60 * 60 * 24);

#[derive(Clone)]
pub struct AuthService<U, S> {
    users: Arc<U>,
    sessions: Arc<S>,
    hasher: Arc<dyn PasswordHasher>,
    /// `None` disables expiry (tests / special cases only).
    session_ttl: Option<Duration>,
    /// `None` disables consecutive-failure lockout (tests / trusted callers).
    login_attempts: Option<Arc<dyn LoginAttemptStore>>,
}

impl<U, S> AuthService<U, S>
where
    U: UserDirectory + 'static,
    S: SessionStore + 'static,
{
    pub fn new(users: Arc<U>, sessions: Arc<S>) -> Self {
        Self {
            users,
            sessions,
            hasher: default_hasher(),
            session_ttl: Some(DEFAULT_SESSION_TTL),
            login_attempts: None,
        }
    }

    /// Enable consecutive-failure lockout ([`crate::MAX_FAILURES`] failures  
    /// [`crate::LOCK_SECS`] lock, cleared on success). Product hosts should set
    /// this; in-memory stores are per-process, Pg stores span instances.
    pub fn with_login_attempts(mut self, store: Arc<dyn LoginAttemptStore>) -> Self {
        self.login_attempts = Some(store);
        self
    }

    pub fn with_hasher(mut self, hasher: Arc<dyn PasswordHasher>) -> Self {
        self.hasher = hasher;
        self
    }

    pub fn with_session_ttl(mut self, ttl: Duration) -> Self {
        self.session_ttl = Some(ttl);
        self
    }

    /// Disable absolute session expiry (prefer TTL in product code).
    pub fn without_session_expiry(mut self) -> Self {
        self.session_ttl = None;
        self
    }

    pub fn users(&self) -> &U {
        &self.users
    }

    pub fn sessions(&self) -> &S {
        &self.sessions
    }

    pub fn hasher(&self) -> &dyn PasswordHasher {
        self.hasher.as_ref()
    }

    pub fn session_ttl(&self) -> Option<Duration> {
        self.session_ttl
    }

    /// Hash a raw password with the configured hasher (for seeding / registration).
    pub fn hash_password(&self, raw: &str) -> AuthResult<String> {
        self.hasher.hash(raw)
    }

    pub async fn login(&self, username: &str, password: &str) -> AuthResult<SessionRecord> {
        self.login_with_context(username, password, None, None)
            .await
    }

    /// Bind which **entry** (port) this session is using. Orthogonal to attrs.
    ///
    /// `entry_id` must be in [`UserAccount::allowed_entries`] when provided —
    /// clients cannot self-elevate into an arbitrary entry.
    pub async fn login_with_entry(
        &self,
        username: &str,
        password: &str,
        entry_id: Option<&str>,
    ) -> AuthResult<SessionRecord> {
        self.login_with_context(username, password, entry_id, None)
            .await
    }

    /// Login with lockout scoped by `(username, client_ip)`.
    ///
    /// `client_ip` must come from the trusted socket peer — never from
    /// forwarded headers. `None` still locks, using a shared missing-IP bucket.
    pub async fn login_with_context(
        &self,
        username: &str,
        password: &str,
        entry_id: Option<&str>,
        client_ip: Option<&str>,
    ) -> AuthResult<SessionRecord> {
        let Some(guard) = self.login_attempts.clone() else {
            return self.login_inner(username, password, entry_id).await;
        };
        let key = attempt_key(username, client_ip);
        let now = unix_now();
        let state = guard.get(&key).await?;
        if state.is_locked(now) {
            return Err(AuthError::Locked {
                retry_after_secs: state.retry_after_secs(now),
            });
        }
        match self.login_inner(username, password, entry_id).await {
            Ok(session) => {
                guard.clear(&key).await?;
                Ok(session)
            }
            Err(e) => {
                guard.record_failure(&key, now).await?;
                Err(e)
            }
        }
    }

    async fn login_inner(
        &self,
        username: &str,
        password: &str,
        entry_id: Option<&str>,
    ) -> AuthResult<SessionRecord> {
        // Missing-user paths still run verify against a stable dummy hash so
        // timing does not trivially enumerate usernames.
        static DUMMY_HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        let user = self.users.find_by_username(username).await?;
        let encoded = if let Some(u) = user.as_ref() {
            u.password.clone()
        } else {
            DUMMY_HASH
                .get_or_init(|| {
                    self.hasher
                        .hash("forge-timing-dummy")
                        .unwrap_or_else(|_| "forge-timing-dummy".into())
                })
                .clone()
        };
        let password_ok = self.hasher.verify(password, &encoded)?;
        let Some(user) = user else {
            return Err(AuthError::InvalidCredentials);
        };
        if !password_ok {
            return Err(AuthError::InvalidCredentials);
        }
        // Do not reveal disabled/deleted state at login; session invalidation
        // still checks authoritative status on every authenticated request.
        if require_active(&user).is_err() {
            return Err(AuthError::InvalidCredentials);
        }
        if !user.entry_allowed(entry_id) {
            return Err(AuthError::Forbidden("entry_not_allowed"));
        }
        let now = unix_now();
        let session = SessionRecord {
            session_id: new_session_id(),
            user_id: user.id.clone(),
            permissions: user.permissions.clone(),
            perm_version: user.perm_version,
            entry_id: entry_id.map(str::to_string),
            created_at_unix: now,
            expires_at_unix: expiry_from_ttl(self.session_ttl, now),
            tenant: crate::session::TenantBinding::single_default(),
            app_key: None,
            product_id: None,
        };
        self.sessions.create(session.clone()).await?;
        Ok(session)
    }

    pub async fn authenticate(
        &self,
        session_id: &str,
    ) -> AuthResult<(SessionRecord, UserAccount, Identity)> {
        let session = self
            .sessions
            .get(session_id)
            .await?
            .ok_or(AuthError::Unauthorized("session missing"))?;

        if session.is_expired_now() {
            let _ = self.sessions.delete(session_id).await;
            return Err(AuthError::Unauthorized("session expired"));
        }

        let mut user = self
            .users
            .find_by_id(&session.user_id)
            .await?
            .ok_or(AuthError::Unauthorized("user missing"))?;

        // Session cache is not authoritative: active flag, perm_version, and
        // entry allow-list always come from the directory.
        let state = PrincipalState::from_user(&user);
        SessionValidator::validate_principal(&session, &state)?;

        // Tenant authority is membership-scoped. The snapshot is written at
        // login / tenant switch and refreshed by revocation on role changes.
        if matches!(session.tenant, crate::session::TenantBinding::Tenant { .. }) && !user.is_super_admin {
            user.permissions = session.permissions.clone();
        }

        let identity = Identity {
            user_id: Some(user.id.clone()),
            entry: session.entry_id.clone().map(EntryId::new),
            attrs: user.attrs.clone(),
            perm_version: user.perm_version,
        };

        Ok((session, user, identity))
    }

    pub async fn require_permission(
        &self,
        session_id: &str,
        permission: &str,
    ) -> AuthResult<(SessionRecord, UserAccount, Identity)> {
        let (session, user, identity) = self.authenticate(session_id).await?;
        let ok = permissions_grant(user.permissions.iter().map(String::as_str), permission);
        if !ok {
            return Err(AuthError::Forbidden("missing permission"));
        }
        Ok((session, user, identity))
    }

    pub async fn disable_user(&self, user_id: &str) -> AuthResult<()> {
        let mut user = self
            .users
            .find_by_id(user_id)
            .await?
            .ok_or(AuthError::UserNotFound)?;
        user.status = UserStatus::Disabled;
        self.users.save(user).await?;
        self.sessions.revoke_user(user_id).await?;
        Ok(())
    }

    pub async fn set_permissions(
        &self,
        user_id: &str,
        permissions: Vec<String>,
    ) -> AuthResult<u64> {
        let mut user = self
            .users
            .find_by_id(user_id)
            .await?
            .ok_or(AuthError::UserNotFound)?;
        user.permissions = permissions;
        user.perm_version = user.perm_version.saturating_add(1);
        let version = user.perm_version;
        self.users.save(user).await?;
        Ok(version)
    }

    /// Replace the entry allow-list and revoke existing sessions (entry changes
    /// are security-sensitive; stale entry bindings must not survive).
    pub async fn set_allowed_entries(&self, user_id: &str, entries: Vec<String>) -> AuthResult<()> {
        let mut user = self
            .users
            .find_by_id(user_id)
            .await?
            .ok_or(AuthError::UserNotFound)?;
        user.allowed_entries = entries;
        self.users.save(user).await?;
        self.sessions.revoke_user(user_id).await?;
        Ok(())
    }

    /// Reset password and revoke sessions. Pass `keep_session_id` to preserve the
    /// active self-service reset/change session; admin resets pass `None`.
    pub async fn reset_password(
        &self,
        user_id: &str,
        new_password: &str,
        keep_session_id: Option<&str>,
    ) -> AuthResult<()> {
        crate::password::validate_password(new_password).map_err(AuthError::Message)?;
        let mut user = self
            .users
            .find_by_id(user_id)
            .await?
            .ok_or(AuthError::UserNotFound)?;
        user.password = self.hasher.hash(new_password)?;
        self.users.save(user).await?;
        self.sessions
            .revoke_user_except(user_id, keep_session_id)
            .await?;
        Ok(())
    }

    pub async fn logout(&self, session_id: &str) -> AuthResult<()> {
        self.sessions.delete(session_id).await
    }
}

impl<U, S> SessionInvalidation for AuthService<U, S>
where
    U: UserDirectory + 'static,
    S: SessionStore + 'static,
{
    fn revoke_user_sessions<'a>(
        &'a self,
        user_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            self.sessions
                .revoke_user(user_id)
                .await
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    }

    fn bump_perm_version<'a>(
        &'a self,
        user_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<u64, String>> + Send + 'a>> {
        Box::pin(async move {
            let mut user = self
                .users
                .find_by_id(user_id)
                .await
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "user not found".to_string())?;
            user.perm_version = user.perm_version.saturating_add(1);
            let v = user.perm_version;
            self.users.save(user).await.map_err(|e| e.to_string())?;
            Ok(v)
        })
    }
}
