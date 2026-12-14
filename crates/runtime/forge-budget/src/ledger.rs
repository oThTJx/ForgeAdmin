//! Reservation ledger contract + in-memory implementation.
//!
//! Reserve before the provider call, settle to actual cost after, release when
//! the call never consumed budget. Reservations expire so a crashed process
//! cannot hold a tenant's budget hostage.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::policy::BudgetPolicyRecord;
use crate::status::{compute_status, BudgetStatusView};
use crate::window::window_start_unix_ms;

/// Stale reservations are released after this TTL by the next ledger operation.
pub const DEFAULT_RESERVATION_TTL_MS: u64 = 15 * 60 * 1000;

pub struct ReserveRequest<'a> {
    pub policy: &'a BudgetPolicyRecord,
    pub request_id: &'a str,
    pub estimated_micros: u64,
    pub now_unix_ms: u64,
}

/// One policy's hold on estimated spend for a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetLease {
    pub policy_id: String,
    pub request_id: String,
    pub window_start_unix_ms: u64,
    pub reserved_micros: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetDeny {
    pub policy_id: String,
    pub window_start_unix_ms: u64,
    pub limit_micros: u64,
    pub spent_micros: u64,
    pub reserved_micros: u64,
    pub estimated_micros: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReserveOutcome {
    Reserved(BudgetLease),
    /// A retry of a request whose spend is already booked; the call may proceed.
    AlreadySettled(BudgetLease),
    Denied(BudgetDeny),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetAlertRecord {
    pub policy_id: String,
    pub policy_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    pub window_start_unix_ms: u64,
    pub threshold_bps: u32,
    pub spent_micros: u64,
    pub created_at_unix_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BudgetLedgerError {
    #[error("budget ledger backend error: {0}")]
    Backend(String),
}

/// Persistence seam for policy windows. Implementations must be atomic per
/// `(policy, request)` and must never let `spent + reserved` cross a hard limit.
pub trait BudgetLedger: Send + Sync {
    fn reserve(&self, request: ReserveRequest<'_>) -> Result<ReserveOutcome, BudgetLedgerError>;

    fn settle(
        &self,
        lease: &BudgetLease,
        actual_micros: u64,
        now_unix_ms: u64,
    ) -> Result<(), BudgetLedgerError>;

    fn release(&self, lease: &BudgetLease) -> Result<(), BudgetLedgerError>;

    /// Spend + reservation pressure for the policy's current window.
    fn snapshot(
        &self,
        policy: &BudgetPolicyRecord,
        now_unix_ms: u64,
    ) -> Result<BudgetStatusView, BudgetLedgerError>;

    /// Reservations still holding budget right now; deletion guard.
    fn active_reservation_count(&self, policy_id: &str) -> Result<u64, BudgetLedgerError>;

    fn alerts(&self, limit: usize) -> Result<Vec<BudgetAlertRecord>, BudgetLedgerError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReservationState {
    Reserved,
    Settled,
    Released,
}

#[derive(Debug, Clone)]
struct Reservation {
    window_start_unix_ms: u64,
    reserved_micros: u64,
    state: ReservationState,
    expires_at_unix_ms: u64,
}

#[derive(Default)]
struct MemoryState {
    spent: BTreeMap<(String, u64), u64>,
    reservations: BTreeMap<(String, String), Reservation>,
    policies: BTreeMap<String, BudgetPolicyRecord>,
    alerts: BTreeMap<(String, u64, u32), BudgetAlertRecord>,
}

/// Process-local ledger for tests, fixtures, and single-node deployments.
#[derive(Default)]
pub struct MemoryBudgetLedger {
    state: Mutex<MemoryState>,
}

impl MemoryBudgetLedger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    pub fn spent_micros(&self, policy_id: &str, window_start_unix_ms: u64) -> u64 {
        self.state
            .lock()
            .ok()
            .and_then(|state| {
                state
                    .spent
                    .get(&(policy_id.to_string(), window_start_unix_ms))
                    .copied()
            })
            .unwrap_or(0)
    }

    /// Spend across every window (test/ops introspection).
    pub fn total_spent_micros(&self, policy_id: &str) -> u64 {
        self.state
            .lock()
            .map(|state| {
                state
                    .spent
                    .iter()
                    .filter(|((id, _), _)| id == policy_id)
                    .fold(0u64, |sum, (_, spent)| sum.saturating_add(*spent))
            })
            .unwrap_or(0)
    }

    /// Money currently held by reservations for a policy (all windows).
    pub fn total_reserved_micros(&self, policy_id: &str) -> u64 {
        self.state
            .lock()
            .map(|state| {
                state
                    .reservations
                    .iter()
                    .filter(|((id, _), reservation)| {
                        id == policy_id && reservation.state == ReservationState::Reserved
                    })
                    .fold(0u64, |sum, (_, reservation)| {
                        sum.saturating_add(reservation.reserved_micros)
                    })
            })
            .unwrap_or(0)
    }

    pub fn open_reservation_count(&self) -> usize {
        self.state
            .lock()
            .map(|state| {
                state
                    .reservations
                    .values()
                    .filter(|reservation| reservation.state == ReservationState::Reserved)
                    .count()
            })
            .unwrap_or(0)
    }
}

impl BudgetLedger for MemoryBudgetLedger {
    fn reserve(&self, request: ReserveRequest<'_>) -> Result<ReserveOutcome, BudgetLedgerError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| BudgetLedgerError::Backend("budget lock poisoned".into()))?;
        let policy = request.policy;
        let window_start = window_start_unix_ms(policy.budget_window, request.now_unix_ms);
        state.policies.insert(policy.id.clone(), policy.clone());

        let key = (policy.id.clone(), request.request_id.to_string());
        if let Some(existing) = state.reservations.get(&key) {
            match existing.state {
                ReservationState::Settled => {
                    return Ok(ReserveOutcome::AlreadySettled(lease_from(&key, existing)))
                }
                ReservationState::Reserved if existing.expires_at_unix_ms > request.now_unix_ms => {
                    return Ok(ReserveOutcome::Reserved(lease_from(&key, existing)))
                }
                _ => {}
            }
        }

        sweep_expired(&mut state, &policy.id, request.now_unix_ms);

        let spent = state
            .spent
            .get(&(policy.id.clone(), window_start))
            .copied()
            .unwrap_or(0);
        let reserved = reserved_in_window(&state, &policy.id, window_start, request.now_unix_ms);
        let projected = spent
            .saturating_add(reserved)
            .saturating_add(request.estimated_micros);
        if policy.hard_stop && projected > policy.limit_micros {
            emit_alerts(
                &mut state,
                policy,
                window_start,
                spent.saturating_add(reserved),
                request.now_unix_ms,
            );
            return Ok(ReserveOutcome::Denied(BudgetDeny {
                policy_id: policy.id.clone(),
                window_start_unix_ms: window_start,
                limit_micros: policy.limit_micros,
                spent_micros: spent,
                reserved_micros: reserved,
                estimated_micros: request.estimated_micros,
            }));
        }

        let reservation = Reservation {
            window_start_unix_ms: window_start,
            reserved_micros: request.estimated_micros,
            state: ReservationState::Reserved,
            expires_at_unix_ms: request
                .now_unix_ms
                .saturating_add(DEFAULT_RESERVATION_TTL_MS),
        };
        let lease = lease_from(&key, &reservation);
        state.reservations.insert(key, reservation);
        Ok(ReserveOutcome::Reserved(lease))
    }

    fn settle(
        &self,
        lease: &BudgetLease,
        actual_micros: u64,
        now_unix_ms: u64,
    ) -> Result<(), BudgetLedgerError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| BudgetLedgerError::Backend("budget lock poisoned".into()))?;
        let key = (lease.policy_id.clone(), lease.request_id.clone());
        let Some(reservation) = state.reservations.get_mut(&key) else {
            return Ok(());
        };
        if reservation.state == ReservationState::Settled {
            return Ok(());
        }
        let window_start = reservation.window_start_unix_ms;
        reservation.state = ReservationState::Settled;
        reservation.reserved_micros = 0;

        let spent_entry = state
            .spent
            .entry((lease.policy_id.clone(), window_start))
            .or_insert(0);
        *spent_entry = spent_entry.saturating_add(actual_micros);
        let spent = *spent_entry;
        if let Some(policy) = state.policies.get(&lease.policy_id).cloned() {
            emit_alerts(&mut state, &policy, window_start, spent, now_unix_ms);
        }
        Ok(())
    }

    fn release(&self, lease: &BudgetLease) -> Result<(), BudgetLedgerError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| BudgetLedgerError::Backend("budget lock poisoned".into()))?;
        let key = (lease.policy_id.clone(), lease.request_id.clone());
        if let Some(reservation) = state.reservations.get_mut(&key) {
            if reservation.state == ReservationState::Reserved {
                reservation.state = ReservationState::Released;
                reservation.reserved_micros = 0;
            }
        }
        Ok(())
    }

    fn snapshot(
        &self,
        policy: &BudgetPolicyRecord,
        now_unix_ms: u64,
    ) -> Result<BudgetStatusView, BudgetLedgerError> {
        let state = self
            .state
            .lock()
            .map_err(|_| BudgetLedgerError::Backend("budget lock poisoned".into()))?;
        let window_start = window_start_unix_ms(policy.budget_window, now_unix_ms);
        let spent = state
            .spent
            .get(&(policy.id.clone(), window_start))
            .copied()
            .unwrap_or(0);
        let reserved = reserved_in_window(&state, &policy.id, window_start, now_unix_ms);
        Ok(compute_status(policy, spent, reserved, now_unix_ms))
    }

    fn active_reservation_count(&self, policy_id: &str) -> Result<u64, BudgetLedgerError> {
        let state = self
            .state
            .lock()
            .map_err(|_| BudgetLedgerError::Backend("budget lock poisoned".into()))?;
        let now = now_unix_ms();
        Ok(state
            .reservations
            .iter()
            .filter(|((id, _), reservation)| {
                id == policy_id
                    && reservation.state == ReservationState::Reserved
                    && reservation.expires_at_unix_ms > now
            })
            .count() as u64)
    }

    fn alerts(&self, limit: usize) -> Result<Vec<BudgetAlertRecord>, BudgetLedgerError> {
        let state = self
            .state
            .lock()
            .map_err(|_| BudgetLedgerError::Backend("budget lock poisoned".into()))?;
        let mut rows: Vec<_> = state.alerts.values().cloned().collect();
        rows.sort_by(|left, right| {
            right
                .created_at_unix_ms
                .cmp(&left.created_at_unix_ms)
                .then_with(|| left.policy_id.cmp(&right.policy_id))
        });
        rows.truncate(limit);
        Ok(rows)
    }
}

fn lease_from(key: &(String, String), reservation: &Reservation) -> BudgetLease {
    BudgetLease {
        policy_id: key.0.clone(),
        request_id: key.1.clone(),
        window_start_unix_ms: reservation.window_start_unix_ms,
        reserved_micros: reservation.reserved_micros,
    }
}

fn sweep_expired(state: &mut MemoryState, policy_id: &str, now_unix_ms: u64) {
    for ((id, _), reservation) in state.reservations.iter_mut() {
        if id == policy_id
            && reservation.state == ReservationState::Reserved
            && reservation.expires_at_unix_ms <= now_unix_ms
        {
            reservation.state = ReservationState::Released;
            reservation.reserved_micros = 0;
        }
    }
}

fn reserved_in_window(
    state: &MemoryState,
    policy_id: &str,
    window_start_unix_ms: u64,
    now_unix_ms: u64,
) -> u64 {
    state
        .reservations
        .iter()
        .filter(|((id, _), reservation)| {
            id == policy_id
                && reservation.window_start_unix_ms == window_start_unix_ms
                && reservation.state == ReservationState::Reserved
                && reservation.expires_at_unix_ms > now_unix_ms
        })
        .fold(0u64, |sum, (_, reservation)| {
            sum.saturating_add(reservation.reserved_micros)
        })
}

fn emit_alerts(
    state: &mut MemoryState,
    policy: &BudgetPolicyRecord,
    window_start_unix_ms: u64,
    spent_micros: u64,
    now_unix_ms: u64,
) {
    if policy.limit_micros == 0 {
        return;
    }
    let ratio_bps = u128::from(spent_micros) * 10_000 / u128::from(policy.limit_micros);
    for threshold in &policy.alert_thresholds_bps {
        if ratio_bps < u128::from(*threshold) {
            continue;
        }
        let key = (policy.id.clone(), window_start_unix_ms, *threshold);
        if state.alerts.contains_key(&key) {
            continue;
        }
        let record = BudgetAlertRecord {
            policy_id: policy.id.clone(),
            policy_name: policy.name.clone(),
            tenant_id: policy.scope.tenant_id.clone(),
            route: policy.scope.route.clone(),
            window_start_unix_ms,
            threshold_bps: *threshold,
            spent_micros,
            created_at_unix_ms: now_unix_ms,
        };
        tracing::warn!(
            policy_id = %record.policy_id,
            threshold_bps = record.threshold_bps,
            spent_micros = record.spent_micros,
            "budget threshold crossed"
        );
        state.alerts.insert(key, record);
    }
}

fn now_unix_ms() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}
