use crate::error::AuthResult;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct SessionRecord {
    pub session_id: String,
    pub user_id: String,
    /// Snapshot at login — must not be trusted alone (ADR-002).
    pub permissions: Vec<String>,
    pub perm_version: u64,
    /// Entry (port) bound at login (ADR-010).
    pub entry_id: Option<String>,
}

pub trait SessionStore: Send + Sync {
    fn create(&self, session: SessionRecord) -> AuthResult<()>;
    fn get(&self, session_id: &str) -> AuthResult<Option<SessionRecord>>;
    fn delete(&self, session_id: &str) -> AuthResult<()>;
    fn revoke_user(&self, user_id: &str) -> AuthResult<usize>;
}

#[derive(Clone, Default)]
pub struct MemorySessionStore {
    by_id: Arc<Mutex<HashMap<String, SessionRecord>>>,
}

impl MemorySessionStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn new_session_id() -> String {
        Uuid::new_v4().to_string()
    }
}

impl SessionStore for MemorySessionStore {
    fn create(&self, session: SessionRecord) -> AuthResult<()> {
        let mut guard = self.by_id.lock().expect("poison");
        guard.insert(session.session_id.clone(), session);
        Ok(())
    }

    fn get(&self, session_id: &str) -> AuthResult<Option<SessionRecord>> {
        let guard = self.by_id.lock().expect("poison");
        Ok(guard.get(session_id).cloned())
    }

    fn delete(&self, session_id: &str) -> AuthResult<()> {
        let mut guard = self.by_id.lock().expect("poison");
        guard.remove(session_id);
        Ok(())
    }

    fn revoke_user(&self, user_id: &str) -> AuthResult<usize> {
        let mut guard = self.by_id.lock().expect("poison");
        let before = guard.len();
        guard.retain(|_, s| s.user_id != user_id);
        Ok(before - guard.len())
    }
}

