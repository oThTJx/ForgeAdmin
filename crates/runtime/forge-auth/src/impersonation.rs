//! Support impersonation grants (W6 Task 50).
//!
//! A grant is not a membership: it is a time-boxed, audited delegation carried
//! by a dedicated session. Reads are permitted by default; writes require an
//! explicit `read_only = false` grant and step-up elsewhere.

use serde::{Deserialize, Serialize};

/// Hard ceiling for one impersonation session, regardless of request.
pub const IMPERSONATION_MAX_TTL_SECS: u64 = 3600;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpersonationGrant {
    pub actor_user_id: String,
    pub tenant_id: String,
    pub tenant_product_id: Option<String>,
    pub reason: String,
    pub ticket: String,
    pub read_only: bool,
    pub started_at_unix: u64,
    pub expires_at_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImpersonationError {
    MissingReason,
    MissingTicket,
    TtlOutOfRange { requested: u64, max: u64 },
    Expired,
}

impl ImpersonationError {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::MissingReason => "impersonation_reason_required",
            Self::MissingTicket => "impersonation_ticket_required",
            Self::TtlOutOfRange { .. } => "impersonation_ttl_out_of_range",
            Self::Expired => "impersonation_expired",
        }
    }
}

impl ImpersonationGrant {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        actor_user_id: impl Into<String>,
        tenant_id: impl Into<String>,
        tenant_product_id: Option<String>,
        reason: &str,
        ticket: &str,
        read_only: bool,
        started_at_unix: u64,
        ttl_secs: u64,
    ) -> Result<Self, ImpersonationError> {
        let reason = reason.trim().to_string();
        if reason.is_empty() {
            return Err(ImpersonationError::MissingReason);
        }
        let ticket = ticket.trim().to_string();
        if ticket.is_empty() {
            return Err(ImpersonationError::MissingTicket);
        }
        if ttl_secs == 0 || ttl_secs > IMPERSONATION_MAX_TTL_SECS {
            return Err(ImpersonationError::TtlOutOfRange {
                requested: ttl_secs,
                max: IMPERSONATION_MAX_TTL_SECS,
            });
        }
        Ok(Self {
            actor_user_id: actor_user_id.into(),
            tenant_id: tenant_id.into(),
            tenant_product_id,
            reason,
            ticket,
            read_only,
            started_at_unix,
            expires_at_unix: started_at_unix.saturating_add(ttl_secs),
        })
    }

    pub fn is_expired(&self, now_unix: u64) -> bool {
        now_unix >= self.expires_at_unix
    }

    /// Reads always pass; writes need a grant that is explicitly not read-only.
    pub fn allows_write(&self) -> bool {
        !self.read_only
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(ttl: u64, read_only: bool) -> Result<ImpersonationGrant, ImpersonationError> {
        ImpersonationGrant::new(
            "actor",
            "acme",
            None,
            "support ticket",
            "T-1",
            read_only,
            1_000,
            ttl,
        )
    }

    #[test]
    fn reason_and_ticket_are_required() {
        assert_eq!(
            ImpersonationGrant::new("a", "acme", None, "  ", "T-1", true, 0, 60),
            Err(ImpersonationError::MissingReason)
        );
        assert_eq!(
            ImpersonationGrant::new("a", "acme", None, "why", "", true, 0, 60),
            Err(ImpersonationError::MissingTicket)
        );
    }

    #[test]
    fn ttl_is_bounded_by_one_hour() {
        assert!(matches!(
            grant(3_601, true),
            Err(ImpersonationError::TtlOutOfRange { max: 3600, .. })
        ));
        assert!(matches!(
            grant(0, true),
            Err(ImpersonationError::TtlOutOfRange { requested: 0, .. })
        ));
        assert_eq!(grant(3_600, true).unwrap().expires_at_unix, 4_600);
    }

    #[test]
    fn expiry_and_write_capability_are_explicit() {
        let read_only = grant(60, true).unwrap();
        assert!(!read_only.is_expired(1_059));
        assert!(read_only.is_expired(1_060));
        assert!(!read_only.allows_write());
        assert!(grant(60, false).unwrap().allows_write());
    }

    #[test]
    fn control_scope_cannot_impersonate() {
        let control = crate::session::SessionRecord::build(
            "s",
            "u",
            vec![],
            1,
            None,
            0,
            None,
            crate::session::TenantBinding::Global,
            None,
        )
        .unwrap();
        assert!(control
            .with_impersonation(grant(60, true).unwrap())
            .is_err());
    }

    #[test]
    fn impersonation_tenant_must_match_the_session() {
        let mut base = crate::session::SessionRecord::build(
            "s",
            "u",
            vec![],
            1,
            None,
            0,
            None,
            crate::session::TenantBinding::tenant("acme"),
            None,
        )
        .unwrap();
        base = base.with_impersonation(grant(60, true).unwrap()).unwrap();
        assert_eq!(base.impersonation.as_ref().unwrap().tenant_id, "acme");

        let other = crate::session::SessionRecord::build(
            "s2",
            "u",
            vec![],
            1,
            None,
            0,
            None,
            crate::session::TenantBinding::tenant("other"),
            None,
        )
        .unwrap();
        assert!(other.with_impersonation(grant(60, true).unwrap()).is_err());
    }
}
