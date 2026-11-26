use crate::error::{AuthError, AuthResult};
use crate::session::{MemorySessionStore, SessionRecord, SessionStore};
use crate::user::{require_active, UserAccount, UserDirectory, UserStatus};
use forge_core::{EntryId, Identity, SessionInvalidation};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

#[derive(Clone)]
pub struct AuthService<U, S> {
    users: Arc<U>,
    sessions: Arc<S>,
}

impl<U, S> AuthService<U, S>
where
    U: UserDirectory + 'static,
    S: SessionStore + 'static,
{
    pub fn new(users: Arc<U>, sessions: Arc<S>) -> Self {
        Self { users, sessions }
    }

    pub fn users(&self) -> &U {
        &self.users
    }

    pub fn sessions(&self) -> &S {
        &self.sessions
    }

    pub fn login(&self, username: &str, password: &str) -> AuthResult<SessionRecord> {
        self.login_with_entry(username, password, None)
    }

    /// Bind which **entry** (port) this session is using. Orthogonal to attrs.
    pub fn login_with_entry(
        &self,
        username: &str,
        password: &str,
        entry_id: Option<&str>,
    ) -> AuthResult<SessionRecord> {
        let user = self
            .users
            .find_by_username(username)?
            .ok_or(AuthError::InvalidCredentials)?;
        require_active(&user)?;
        if user.password != password {
            return Err(AuthError::InvalidCredentials);
        }
        let session = SessionRecord {
            session_id: MemorySessionStore::new_session_id(),
            user_id: user.id.clone(),
            permissions: user.permissions.clone(),
            perm_version: user.perm_version,
            entry_id: entry_id.map(str::to_string),
        };
        self.sessions.create(session.clone())?;
        Ok(session)
    }

    pub fn authenticate(
        &self,
        session_id: &str,
    ) -> AuthResult<(SessionRecord, UserAccount, Identity)> {
        let session = self
            .sessions
            .get(session_id)?
            .ok_or(AuthError::Unauthorized("session missing"))?;

        let user = self
            .users
            .find_by_id(&session.user_id)?
            .ok_or(AuthError::Unauthorized("user missing"))?;

        require_active(&user)?;

        if session.perm_version != user.perm_version {
            return Err(AuthError::Unauthorized("permission version stale"));
        }

        let identity = Identity {
            user_id: Some(user.id.clone()),
            entry: session.entry_id.clone().map(EntryId::new),
            attrs: user.attrs.clone(),
            perm_version: user.perm_version,
        };

        Ok((session, user, identity))
    }

    pub fn require_permission(
        &self,
        session_id: &str,
        permission: &str,
    ) -> AuthResult<(SessionRecord, UserAccount, Identity)> {
        let (session, user, identity) = self.authenticate(session_id)?;
        let ok = user.permissions.iter().any(|p| p == permission || p == "*");
        if !ok {
            return Err(AuthError::Forbidden("missing permission"));
        }
        Ok((session, user, identity))
    }

    pub fn disable_user(&self, user_id: &str) -> AuthResult<()> {
        let mut user = self
            .users
            .find_by_id(user_id)?
            .ok_or(AuthError::UserNotFound)?;
        user.status = UserStatus::Disabled;
        self.users.save(user)?;
        self.sessions.revoke_user(user_id)?;
        Ok(())
    }

    pub fn set_permissions(&self, user_id: &str, permissions: Vec<String>) -> AuthResult<u64> {
        let mut user = self
            .users
            .find_by_id(user_id)?
            .ok_or(AuthError::UserNotFound)?;
        user.permissions = permissions;
        user.perm_version = user.perm_version.saturating_add(1);
        let version = user.perm_version;
        self.users.save(user)?;
        Ok(version)
    }

    pub fn logout(&self, session_id: &str) -> AuthResult<()> {
        self.sessions.delete(session_id)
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
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "user not found".to_string())?;
            user.perm_version = user.perm_version.saturating_add(1);
            let v = user.perm_version;
            self.users.save(user).map_err(|e| e.to_string())?;
            Ok(v)
        })
    }
}
