//! Standalone LLM budget governance.
//!
//! Budgets answer one question: *may this call spend more money right now?*
//! The answer needs a policy (who/what is capped, over which window), a
//! reservation ledger (money is held before the provider call and settled to
//! actual cost after), and projections/alerts so operators see pressure before
//! the hard stop fires.
//!
//! The crate is deliberately I/O-free: [`BudgetLedger`] is the persistence
//! seam. Postgres and in-memory implementations live with their owners.

mod book;
mod ledger;
mod policy;
mod status;
mod window;

pub use book::{BudgetBook, BudgetBookError, BudgetHold};
pub use ledger::{
    BudgetAlertRecord, BudgetDeny, BudgetLease, BudgetLedger, BudgetLedgerError,
    MemoryBudgetLedger, ReserveOutcome, ReserveRequest, DEFAULT_RESERVATION_TTL_MS,
};
pub use policy::{
    validate_policy, validate_thresholds_bps, BudgetPolicyCatalog, BudgetPolicyError,
    BudgetPolicyRecord, BudgetScope, BudgetScopeKind, BudgetState, BudgetWindow,
    DEFAULT_ALERT_THRESHOLDS_BPS,
};
pub use status::{compute_status, BudgetStatusView};
pub use window::{window_end_unix_ms, window_start_unix_ms};
