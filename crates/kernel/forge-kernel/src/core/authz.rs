//! Authz primitives (ADR-002 / ADR-010).

use super::principal::{AttrMap, EntryId};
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

/// Allow / deny effect for an authorization decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionEffect {
    Allow,
    Deny,
}

/// Row-level constraint obligation (never-true when `values` is empty).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowConstraint {
    pub key: String,
    pub values: Vec<String>,
}

impl RowConstraint {
    pub fn new(
        key: impl Into<String>,
        values: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            key: key.into(),
            values: values.into_iter().map(Into::into).collect(),
        }
    }

    pub fn never_true(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            values: Vec::new(),
        }
    }

    pub fn is_never_true(&self) -> bool {
        self.values.is_empty()
    }
}

/// Fields that must be hidden from the principal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FieldMask {
    pub hidden: Vec<String>,
}

impl FieldMask {
    pub fn hidden(fields: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            hidden: fields.into_iter().map(Into::into).collect(),
        }
    }

    pub fn contains(&self, field: &str) -> bool {
        self.hidden.iter().any(|f| f == field)
    }
}

/// Typed obligations attached to an allow/deny decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyObligation {
    RowConstraint(RowConstraint),
    FieldMask(FieldMask),
    RequireAudit,
    RequireIdempotency,
}

/// Explainable authorization result with machine-readable reason and obligations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizationDecision {
    pub effect: DecisionEffect,
    pub reason_code: &'static str,
    pub safe_message: Option<&'static str>,
    pub obligations: Vec<PolicyObligation>,
}

impl AuthorizationDecision {
    pub fn allow() -> Self {
        Self {
            effect: DecisionEffect::Allow,
            reason_code: "allow",
            safe_message: None,
            obligations: Vec::new(),
        }
    }

    pub fn deny(reason_code: &'static str) -> Self {
        Self {
            effect: DecisionEffect::Deny,
            reason_code,
            safe_message: None,
            obligations: Vec::new(),
        }
    }

    pub fn with_safe_message(mut self, message: &'static str) -> Self {
        self.safe_message = Some(message);
        self
    }

    pub fn with_obligation(mut self, obligation: PolicyObligation) -> Self {
        self.obligations.push(obligation);
        self
    }

    pub fn with_obligations(
        mut self,
        obligations: impl IntoIterator<Item = PolicyObligation>,
    ) -> Self {
        self.obligations.extend(obligations);
        self
    }

    pub fn allowed(&self) -> bool {
        matches!(self.effect, DecisionEffect::Allow)
    }

    pub fn requires_audit(&self) -> bool {
        self.obligations
            .iter()
            .any(|o| matches!(o, PolicyObligation::RequireAudit))
    }

    pub fn requires_idempotency(&self) -> bool {
        self.obligations
            .iter()
            .any(|o| matches!(o, PolicyObligation::RequireIdempotency))
    }

    pub fn field_mask(&self) -> Option<&FieldMask> {
        self.obligations.iter().find_map(|o| match o {
            PolicyObligation::FieldMask(mask) => Some(mask),
            _ => None,
        })
    }

    pub fn row_constraints(&self) -> impl Iterator<Item = &RowConstraint> {
        self.obligations.iter().filter_map(|o| match o {
            PolicyObligation::RowConstraint(c) => Some(c),
            _ => None,
        })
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
    use super::{
        permissions_grant, AuthorizationDecision, FieldMask, PolicyObligation, RowConstraint,
    };

    #[test]
    fn exact_and_wildcard() {
        assert!(permissions_grant(["notes.access"], "notes.access"));
        assert!(!permissions_grant(["notes.access"], "notes.publish"));
        assert!(permissions_grant(["*"], "notes.publish"));
        assert!(permissions_grant(["a", "*"], "z"));
    }

    #[test]
    fn decision_builders_attach_obligations() {
        let denied = AuthorizationDecision::deny("field_denied")
            .with_obligation(PolicyObligation::FieldMask(FieldMask::hidden(["secret"])));
        assert!(!denied.allowed());
        assert_eq!(denied.reason_code, "field_denied");
        assert!(denied.field_mask().unwrap().contains("secret"));

        let allowed = AuthorizationDecision::allow()
            .with_obligation(PolicyObligation::RequireAudit)
            .with_obligation(PolicyObligation::RowConstraint(RowConstraint::never_true(
                "dept_id",
            )));
        assert!(allowed.allowed());
        assert!(allowed.requires_audit());
        assert!(allowed
            .row_constraints()
            .any(|c| c.key == "dept_id" && c.is_never_true()));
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
