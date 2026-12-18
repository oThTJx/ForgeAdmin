use crate::error::{AuthError, AuthResult};
use forge_kernel::core::AttrMap;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserStatus {
    Active = 0,
    Disabled = 1,
}

#[derive(Debug, Clone)]
pub struct UserAccount {
    pub id: String,
    pub username: String,
    /// Password verifier input: plaintext (demo hasher) or encoded hash (e.g. Argon2).
    pub password: String,
    pub status: UserStatus,
    pub permissions: Vec<String>,
    pub perm_version: u64,
    pub deleted: bool,
    /// App-defined principal attributes (scope claims). Framework does not interpret keys.
    pub attrs: AttrMap,
    /// Login-time entry allowlist. Empty = client may not choose an entry (must be `None`).
    pub allowed_entries: Vec<String>,
    /// UI locale (`zh-CN` | `en-US`).
    pub locale: String,
    /// Deployment-wide platform operator (ADR-031). Not inferred from `*`.
    pub is_super_admin: bool,
}

impl UserAccount {
    pub fn entry_allowed(&self, entry_id: Option<&str>) -> bool {
        match entry_id {
            None => true,
            Some(entry) => self.allowed_entries.iter().any(|e| e == entry),
        }
    }
}

pub type UserDirectoryFuture<'a, T> = Pin<Box<dyn Future<Output = AuthResult<T>> + Send + 'a>>;

pub trait UserDirectory: Send + Sync {
    fn find_by_username(&self, username: &str) -> UserDirectoryFuture<'_, Option<UserAccount>>;
    fn find_by_id(&self, id: &str) -> UserDirectoryFuture<'_, Option<UserAccount>>;
    fn save(&self, user: UserAccount) -> UserDirectoryFuture<'_, ()>;
    /// All non-deleted users (admin listing). Default empty for exotic backends.
    fn list(&self) -> UserDirectoryFuture<'_, Vec<UserAccount>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// Lookup by `attrs.email` (normalized). Soft-deleted rows must still match
    /// so invite / recovery paths can refuse them (design §5.1).
    fn find_by_email(&self, email: &str) -> UserDirectoryFuture<'_, Option<UserAccount>> {
        let needle = email.trim().to_lowercase();
        Box::pin(async move {
            let matches: Vec<_> = self
                .list()
                .await?
                .into_iter()
                .filter(|user| {
                    user.attrs
                        .get("email")
                        .map(|value| value.trim().to_lowercase())
                        .as_deref()
                        == Some(needle.as_str())
                })
                .collect();
            if matches.len() > 1 {
                return Err(AuthError::Forbidden("identifier_ambiguous"));
            }
            Ok(matches.into_iter().next())
        })
    }

    /// Paged listing (username asc) with optional case-insensitive username search.
    /// Default slices [`Self::list`]; database backends should push down LIMIT/OFFSET.
    fn list_page(
        &self,
        query: Option<String>,
        offset: u64,
        limit: u64,
    ) -> UserDirectoryFuture<'_, (Vec<UserAccount>, u64)> {
        Box::pin(async move {
            let all = self.list().await?;
            let filtered: Vec<UserAccount> = match query {
                Some(q) if !q.trim().is_empty() => {
                    let needle = q.to_lowercase();
                    all.into_iter()
                        .filter(|u| u.username.to_lowercase().contains(&needle))
                        .collect()
                }
                _ => all,
            };
            let total = filtered.len() as u64;
            let items = filtered
                .into_iter()
                .skip(offset as usize)
                .take(limit as usize)
                .collect();
            Ok((items, total))
        })
    }
}

#[derive(Clone, Default)]
pub struct MemoryUserDirectory {
    inner: Arc<Mutex<HashMap<String, UserAccount>>>,
    by_name: Arc<Mutex<HashMap<String, String>>>,
}

impl MemoryUserDirectory {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn upsert(&self, user: UserAccount) -> AuthResult<()> {
        self.save(user).await
    }
}

impl UserDirectory for MemoryUserDirectory {
    fn find_by_username(&self, username: &str) -> UserDirectoryFuture<'_, Option<UserAccount>> {
        let username = username.to_string();
        Box::pin(async move {
            let by_name = self.by_name.lock().expect("poison");
            let Some(id) = by_name.get(&username) else {
                return Ok(None);
            };
            let users = self.inner.lock().expect("poison");
            Ok(users.get(id).cloned())
        })
    }

    fn find_by_id(&self, id: &str) -> UserDirectoryFuture<'_, Option<UserAccount>> {
        let id = id.to_string();
        Box::pin(async move {
            let users = self.inner.lock().expect("poison");
            Ok(users.get(&id).cloned())
        })
    }

    fn save(&self, user: UserAccount) -> UserDirectoryFuture<'_, ()> {
        Box::pin(async move {
            let mut by_name = self.by_name.lock().expect("poison");
            let mut users = self.inner.lock().expect("poison");
            if let Some(email) = user
                .attrs
                .get("email")
                .map(|value| value.trim().to_lowercase())
                .filter(|value| !value.is_empty())
            {
                let conflict = users.values().any(|other| {
                    other.id != user.id
                        && other
                            .attrs
                            .get("email")
                            .map(|value| value.trim().to_lowercase())
                            .as_deref()
                            == Some(email.as_str())
                });
                if conflict {
                    return Err(AuthError::BadRequest("user.email_conflict"));
                }
            }
            by_name.insert(user.username.clone(), user.id.clone());
            users.insert(user.id.clone(), user);
            Ok(())
        })
    }

    fn list(&self) -> UserDirectoryFuture<'_, Vec<UserAccount>> {
        Box::pin(async move {
            let users = self.inner.lock().expect("poison");
            let mut out: Vec<_> = users.values().filter(|u| !u.deleted).cloned().collect();
            out.sort_by(|a, b| a.username.cmp(&b.username));
            Ok(out)
        })
    }

    fn find_by_email(&self, email: &str) -> UserDirectoryFuture<'_, Option<UserAccount>> {
        let needle = email.trim().to_lowercase();
        Box::pin(async move {
            let users = self.inner.lock().expect("poison");
            let matches: Vec<_> = users
                .values()
                .filter(|user| {
                    user.attrs
                        .get("email")
                        .map(|value| value.trim().to_lowercase())
                        .as_deref()
                        == Some(needle.as_str())
                })
                .cloned()
                .collect();
            if matches.len() > 1 {
                return Err(AuthError::Forbidden("identifier_ambiguous"));
            }
            Ok(matches.into_iter().next())
        })
    }
}

pub fn require_active(user: &UserAccount) -> AuthResult<()> {
    if user.deleted {
        return Err(AuthError::Unauthorized("user deleted"));
    }
    if user.status == UserStatus::Disabled {
        return Err(AuthError::Unauthorized("user disabled"));
    }
    Ok(())
}

/// Authoritative directory snapshot used when validating a session cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrincipalState {
    pub user_id: String,
    pub active: bool,
    pub perm_version: u64,
    pub entry_allowlist: Vec<String>,
}

impl PrincipalState {
    pub fn from_user(user: &UserAccount) -> Self {
        Self {
            user_id: user.id.clone(),
            active: !user.deleted && user.status == UserStatus::Active,
            perm_version: user.perm_version,
            entry_allowlist: user.allowed_entries.clone(),
        }
    }

    pub fn entry_allowed(&self, entry_id: Option<&str>) -> bool {
        match entry_id {
            None => true,
            Some(entry) => self.entry_allowlist.iter().any(|e| e == entry),
        }
    }
}

/// Compare a session snapshot to authoritative [`PrincipalState`].
pub struct SessionValidator;

impl SessionValidator {
    pub fn validate_principal(
        session: &crate::session::SessionRecord,
        state: &PrincipalState,
    ) -> AuthResult<()> {
        if session.user_id != state.user_id {
            return Err(AuthError::Unauthorized("session user mismatch"));
        }
        if !state.active {
            return Err(AuthError::Unauthorized("user disabled"));
        }
        if session.perm_version != state.perm_version {
            return Err(AuthError::Unauthorized("permission version stale"));
        }
        if !state.entry_allowed(session.entry_id.as_deref()) {
            return Err(AuthError::Unauthorized("entry_not_allowed"));
        }
        Ok(())
    }
}
