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
