//! Four-eyes approval requests for high-risk control-plane actions
//! (W6 Task 51 / 7a).
//!
//! A request is created by one operator, decided by a different one, and
//! consumed exactly once by the guarded action. The store here is the in-memory
//! contract; persistence and routes build on it.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// How long an approval stays valid after it is requested.
pub const APPROVAL_TTL_SECS: u64 = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    Requested,
    Approved,
    Rejected,
    Consumed,
}

impl ApprovalStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Requested => "requested",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Consumed => "consumed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: String,
    pub action: String,
    pub subject_id: String,
    pub requested_by: String,
    pub approved_by: Option<String>,
    pub status: ApprovalStatus,
    pub requested_at_unix: u64,
    pub expires_at_unix: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalError {
    Unknown,
    MissingApproval,
    Expired,
    SelfApproval,
    AlreadyDecided,
    NotApproved,
    AlreadyConsumed,
    SubjectMismatch,
}

impl ApprovalError {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "approval_unknown",
            Self::MissingApproval => "approval_required",
            Self::Expired => "approval_expired",
            Self::SelfApproval => "approval_self_forbidden",
            Self::AlreadyDecided => "approval_already_decided",
            Self::NotApproved => "approval_not_approved",
            Self::AlreadyConsumed => "approval_already_consumed",
            Self::SubjectMismatch => "approval_subject_mismatch",
        }
    }
}

#[derive(Debug, Default)]
pub struct ApprovalStore {
    rows: BTreeMap<String, ApprovalRequest>,
    next_seq: u64,
}

impl ApprovalStore {
    pub fn request(
        &mut self,
        action: &str,
        subject_id: &str,
        requested_by: &str,
        now_unix: u64,
    ) -> ApprovalRequest {
        self.next_seq += 1;
        let request = ApprovalRequest {
            id: format!("apr-{}", self.next_seq),
            action: action.to_string(),
            subject_id: subject_id.to_string(),
            requested_by: requested_by.to_string(),
            approved_by: None,
            status: ApprovalStatus::Requested,
            requested_at_unix: now_unix,
            expires_at_unix: now_unix.saturating_add(APPROVAL_TTL_SECS),
        };
        self.rows.insert(request.id.clone(), request.clone());
        request
    }

    pub fn get(&self, id: &str) -> Option<&ApprovalRequest> {
        self.rows.get(id)
    }

    pub fn approve(
        &mut self,
        id: &str,
        approver: &str,
        now_unix: u64,
    ) -> Result<&ApprovalRequest, ApprovalError> {
        self.decide(id, approver, now_unix, ApprovalStatus::Approved)
    }

    pub fn reject(
        &mut self,
        id: &str,
        approver: &str,
        now_unix: u64,
    ) -> Result<&ApprovalRequest, ApprovalError> {
        self.decide(id, approver, now_unix, ApprovalStatus::Rejected)
    }

    /// Consume an approval exactly once for the action/subject it was raised for.
    pub fn consume(
        &mut self,
        id: &str,
        action: &str,
        subject_id: &str,
        now_unix: u64,
    ) -> Result<(), ApprovalError> {
        let row = self.rows.get(id).ok_or(ApprovalError::Unknown)?;
        match row.status {
            ApprovalStatus::Consumed => return Err(ApprovalError::AlreadyConsumed),
            ApprovalStatus::Rejected | ApprovalStatus::Requested => {
                return Err(ApprovalError::NotApproved)
            }
            ApprovalStatus::Approved => {}
        }
        if row.action != action || row.subject_id != subject_id {
            return Err(ApprovalError::SubjectMismatch);
        }
        if now_unix >= row.expires_at_unix {
            return Err(ApprovalError::Expired);
        }
        let row = self.rows.get_mut(id).ok_or(ApprovalError::Unknown)?;
        row.status = ApprovalStatus::Consumed;
        Ok(())
    }

    fn decide(
        &mut self,
        id: &str,
        approver: &str,
        now_unix: u64,
        outcome: ApprovalStatus,
    ) -> Result<&ApprovalRequest, ApprovalError> {
        let row = self.rows.get(id).ok_or(ApprovalError::Unknown)?;
        match row.status {
            ApprovalStatus::Consumed => return Err(ApprovalError::AlreadyConsumed),
            ApprovalStatus::Approved | ApprovalStatus::Rejected => {
                return Err(ApprovalError::AlreadyDecided)
            }
            ApprovalStatus::Requested => {}
        }
        if now_unix >= row.expires_at_unix {
            return Err(ApprovalError::Expired);
        }
        if row.requested_by == approver {
            return Err(ApprovalError::SelfApproval);
        }
        let row = self.rows.get_mut(id).ok_or(ApprovalError::Unknown)?;
        row.status = outcome;
        row.approved_by = Some(approver.to_string());
        Ok(row)
    }
}

/// Process-wide store for the control plane.
///
/// Approvals are deployment-scoped: one control-plane process owns them, so a
/// process-global is the correct boundary today. Persistence (so a restart does
/// not forget pending requests) is tracked in the plan as the next step.
pub fn global() -> &'static Mutex<ApprovalStore> {
    static STORE: OnceLock<Mutex<ApprovalStore>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(ApprovalStore::default()))
}

/// HTTP mapping for approval failures.
#[cfg(feature = "web")]
pub fn map_error(error: ApprovalError) -> forge_web_axum::WebError {
    use forge_web_axum::WebError;
    match error {
        ApprovalError::Unknown => WebError::NotFound,
        ApprovalError::SubjectMismatch | ApprovalError::NotApproved => {
            WebError::Conflict(error.as_str().into())
        }
        ApprovalError::MissingApproval => WebError::Forbidden(error.as_str().into()),
        ApprovalError::Expired
        | ApprovalError::SelfApproval
        | ApprovalError::AlreadyDecided
        | ApprovalError::AlreadyConsumed => WebError::Forbidden(error.as_str().into()),
    }
}

/// Pure guard used by high-risk handlers.
///
/// `required == false` keeps existing deployments unchanged; when required the
/// caller must present an approved request for exactly this action and subject,
/// and the approval is consumed by the guarded write.
pub fn check(
    required: bool,
    store: &mut ApprovalStore,
    action: &str,
    subject: &str,
    approval_id: Option<&str>,
    now_unix: u64,
) -> Result<(), ApprovalError> {
    if !required {
        return Ok(());
    }
    let Some(id) = approval_id.map(str::trim).filter(|id| !id.is_empty()) else {
        return Err(ApprovalError::MissingApproval);
    };
    store.consume(id, action, subject, now_unix)
}

/// Test seam: pin the requirement instead of reading the environment.
pub fn install_required(required: bool) {
    let _ = REQUIRED.set(required);
}

static REQUIRED: OnceLock<bool> = OnceLock::new();

pub fn approval_required() -> bool {
    if let Some(required) = REQUIRED.get() {
        return *required;
    }
    std::env::var("FORGE_APPROVAL_REQUIRED")
        .ok()
        .is_some_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            )
        })
}

#[cfg(feature = "web")]
pub fn require_approval(
    action: &str,
    subject: &str,
    approval_id: Option<&str>,
) -> Result<(), forge_web_axum::WebError> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    check(
        approval_required(),
        &mut global().lock().expect("approvals"),
        action,
        subject,
        approval_id,
        now,
    )
    .map_err(map_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> ApprovalStore {
        ApprovalStore::default()
    }

    #[test]
    fn request_expires_after_the_ttl() {
        let mut store = store();
        let request = store.request("user.role.grant", "u-1", "ops-a", 1_000);
        assert_eq!(request.status, ApprovalStatus::Requested);
        assert_eq!(request.expires_at_unix, 1_000 + APPROVAL_TTL_SECS);
        assert_eq!(store.get(&request.id).unwrap().requested_by, "ops-a");
    }

    #[test]
    fn self_approval_is_rejected() {
        let mut store = store();
        let request = store.request("user.super_admin.grant", "u-1", "ops-a", 1_000);
        assert_eq!(
            store.approve(&request.id, "ops-a", 1_100).unwrap_err(),
            ApprovalError::SelfApproval
        );
    }

    #[test]
    fn expiry_and_double_decide_are_enforced() {
        let mut store = store();
        let request = store.request("system_channel.write", "smtp", "ops-a", 1_000);
        assert_eq!(
            store
                .approve(&request.id, "ops-b", 1_000 + APPROVAL_TTL_SECS)
                .unwrap_err(),
            ApprovalError::Expired
        );
        store.approve(&request.id, "ops-b", 1_100).unwrap();
        assert_eq!(
            store.approve(&request.id, "ops-c", 1_200).unwrap_err(),
            ApprovalError::AlreadyDecided
        );
        assert_eq!(
            store.reject(&request.id, "ops-c", 1_200).unwrap_err(),
            ApprovalError::AlreadyDecided
        );
    }

    #[test]
    fn consume_requires_approval_and_matching_subject_then_burns_once() {
        let mut store = store();
        let request = store.request("deployment.role.grant", "role-x", "ops-a", 1_000);
        assert_eq!(
            store
                .consume(&request.id, "deployment.role.grant", "role-x", 1_100)
                .unwrap_err(),
            ApprovalError::NotApproved
        );
        store.approve(&request.id, "ops-b", 1_100).unwrap();
        assert_eq!(
            store
                .consume(&request.id, "deployment.role.grant", "role-y", 1_200)
                .unwrap_err(),
            ApprovalError::SubjectMismatch
        );
        store
            .consume(&request.id, "deployment.role.grant", "role-x", 1_200)
            .unwrap();
        assert_eq!(
            store
                .consume(&request.id, "deployment.role.grant", "role-x", 1_300)
                .unwrap_err(),
            ApprovalError::AlreadyConsumed
        );
    }

    #[test]
    fn unknown_ids_fail_closed() {
        let mut store = store();
        assert_eq!(
            store.approve("missing", "ops-b", 0).unwrap_err(),
            ApprovalError::Unknown
        );
        assert_eq!(
            store.consume("missing", "a", "b", 0).unwrap_err(),
            ApprovalError::Unknown
        );
    }

    #[test]
    #[cfg(feature = "web")]
    fn errors_map_to_stable_http_statuses() {
        use forge_web_axum::WebError;
        assert!(matches!(
            map_error(ApprovalError::Unknown),
            WebError::NotFound
        ));
        assert!(matches!(
            map_error(ApprovalError::SelfApproval),
            WebError::Forbidden(_)
        ));
        assert!(matches!(
            map_error(ApprovalError::NotApproved),
            WebError::Conflict(_)
        ));
        assert!(matches!(
            map_error(ApprovalError::MissingApproval),
            WebError::Forbidden(_)
        ));
    }

    #[test]
    fn guard_is_off_by_default_and_needs_a_consumable_approval_when_on() {
        let mut store = store();
        assert!(check(false, &mut store, "system_channel.write", "smtp", None, 0).is_ok());
        assert_eq!(
            check(
                true,
                &mut store,
                "system_channel.write",
                "smtp",
                None,
                1_000
            )
            .unwrap_err(),
            ApprovalError::MissingApproval
        );
        let request = store.request("system_channel.write", "smtp", "ops-a", 1_000);
        store.approve(&request.id, "ops-b", 1_100).unwrap();
        check(
            true,
            &mut store,
            "system_channel.write",
            "smtp",
            Some(&request.id),
            1_200,
        )
        .unwrap();
        assert_eq!(
            check(
                true,
                &mut store,
                "system_channel.write",
                "smtp",
                Some(&request.id),
                1_300,
            )
            .unwrap_err(),
            ApprovalError::AlreadyConsumed
        );
    }
}
