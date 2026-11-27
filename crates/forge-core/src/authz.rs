//! Authz primitives (ADR-002 / ADR-010).

use crate::principal::{AttrMap, EntryId};
use std::future::Future;
use std::pin::Pin;

/// Who is acting.
///
/// - `entry`: which port / product surface this session came through
/// - `attrs`: app-defined claims for data scope (not framework org types)
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    pub user_id: Option<String>,
    pub entry: Option<EntryId>,
    pub attrs: AttrMap,
    pub perm_version: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorizationDecision {
    Allow,
    Deny { reason_code: &'static str },
}

impl AuthorizationDecision {
    pub fn allowed(&self) -> bool {
        matches!(self, Self::Allow)
    }
}

/// Shared permission match used by Admin / Jobs / Agent principals.
///
/// Exact code match **or** the grant `"*"` (superuser wildcard).
pub fn permissions_grant<'a, I>(granted: I, required: &str) -> bool
where
    I: IntoIterator<Item = &'a str>,
{
    granted.into_iter().any(|p| p == required || p == "*")
}

#[cfg(test)]
mod tests {
    use super::permissions_grant;

    #[test]
    fn exact_and_wildcard() {
        assert!(permissions_grant(["notes.access"], "notes.access"));
        assert!(!permissions_grant(["notes.access"], "notes.publish"));
        assert!(permissions_grant(["*"], "notes.publish"));
        assert!(permissions_grant(["a", "*"], "z"));
    }
}

/// Hook for session / permission invalidation after high-risk mutations.
pub trait SessionInvalidation: Send + Sync {
    fn revoke_user_sessions<'a>(
        &'a self,
        user_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;

    fn bump_perm_version<'a>(
        &'a self,
        user_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<u64, String>> + Send + 'a>>;
}

/// No-op stub for Kernel MVP.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopSessionInvalidation;

impl SessionInvalidation for NoopSessionInvalidation {
    fn revoke_user_sessions<'a>(
        &'a self,
        _user_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn bump_perm_version<'a>(
        &'a self,
        _user_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<u64, String>> + Send + 'a>> {
        Box::pin(async { Ok(0) })
    }
}
