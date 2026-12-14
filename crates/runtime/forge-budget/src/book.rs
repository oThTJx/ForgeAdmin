//! Multi-policy orchestration: every applicable policy is reserved, settled,
//! or released together.

use crate::ledger::{
    BudgetDeny, BudgetLease, BudgetLedger, BudgetLedgerError, ReserveOutcome, ReserveRequest,
};
use crate::policy::BudgetPolicyRecord;

/// Holds one lease per policy that admitted the request.
#[derive(Debug, Clone, Default)]
pub struct BudgetHold {
    leases: Vec<BudgetLease>,
}

impl BudgetHold {
    pub fn leases(&self) -> &[BudgetLease] {
        &self.leases
    }

    pub fn is_empty(&self) -> bool {
        self.leases.is_empty()
    }

    pub fn len(&self) -> usize {
        self.leases.len()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum BudgetBookError {
    #[error("budget reservation denied for policy `{}`", .0.policy_id)]
    Denied(BudgetDeny),
    #[error(transparent)]
    Ledger(#[from] BudgetLedgerError),
}

/// Coordinates the reserve → settle/release lifecycle for one request.
pub struct BudgetBook<'a> {
    ledger: &'a dyn BudgetLedger,
}

impl<'a> BudgetBook<'a> {
    pub fn new(ledger: &'a dyn BudgetLedger) -> Self {
        Self { ledger }
    }

    /// Reserve every policy. A denial (or backend error) releases any holds
    /// already taken so a request never leaves partial reservations behind.
    pub fn reserve(
        &self,
        policies: &[BudgetPolicyRecord],
        request_id: &str,
        estimated_micros: u64,
        now_unix_ms: u64,
    ) -> Result<BudgetHold, BudgetBookError> {
        let mut leases = Vec::with_capacity(policies.len());
        for policy in policies {
            let outcome = self.ledger.reserve(ReserveRequest {
                policy,
                request_id,
                estimated_micros,
                now_unix_ms,
            });
            match outcome {
                Ok(ReserveOutcome::Reserved(lease) | ReserveOutcome::AlreadySettled(lease)) => {
                    leases.push(lease);
                }
                Ok(ReserveOutcome::Denied(deny)) => {
                    self.release_leases(&leases);
                    return Err(BudgetBookError::Denied(deny));
                }
                Err(err) => {
                    self.release_leases(&leases);
                    return Err(BudgetBookError::Ledger(err));
                }
            }
        }
        Ok(BudgetHold { leases })
    }

    /// Book actual spend against every held policy. Zero-cost calls release.
    pub fn settle(
        &self,
        hold: &BudgetHold,
        actual_micros: u64,
        now_unix_ms: u64,
    ) -> Result<(), BudgetLedgerError> {
        if actual_micros == 0 {
            self.release(hold);
            return Ok(());
        }
        let mut first_error = None;
        for lease in &hold.leases {
            if let Err(err) = self.ledger.settle(lease, actual_micros, now_unix_ms) {
                if first_error.is_none() {
                    first_error = Some(err);
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// Best-effort cleanup; a stuck reservation still expires on its TTL.
    pub fn release(&self, hold: &BudgetHold) {
        self.release_leases(&hold.leases);
    }

    fn release_leases(&self, leases: &[BudgetLease]) {
        for lease in leases {
            if let Err(err) = self.ledger.release(lease) {
                tracing::warn!(
                    policy_id = %lease.policy_id,
                    request_id = %lease.request_id,
                    error = %err,
                    "budget release failed; reservation will expire"
                );
            }
        }
    }
}
