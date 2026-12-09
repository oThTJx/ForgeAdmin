//! Shared hard budget / quota ledger (cross-controller).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use forge_module_ai_api::{error_codes, AiError};
use serde::{Deserialize, Serialize};

use crate::billing::CostMicros;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetRequest {
    pub tenant_id: String,
    pub budget_micros: CostMicros,
    pub reserve_micros: CostMicros,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetLease {
    pub tenant_id: String,
    pub reservation_id: u64,
    pub reserved_micros: CostMicros,
}

pub trait BudgetLedger: Send + Sync {
    fn reserve(&self, request: &BudgetRequest) -> Result<BudgetLease, AiError>;
    fn commit(&self, lease: BudgetLease, actual_micros: CostMicros);
    fn release(&self, lease: BudgetLease);
    fn spent_micros(&self, tenant_id: &str) -> CostMicros;
}

#[derive(Default)]
struct TenantBudget {
    spent_micros: CostMicros,
    reserved_micros: CostMicros,
}

#[derive(Default)]
struct MemoryState {
    tenants: BTreeMap<String, TenantBudget>,
    reservations: BTreeMap<u64, (String, CostMicros)>,
    next_id: u64,
}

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

    /// Open reservations still held (including usage_unknown retains).
    pub fn reserved_micros(&self, tenant_id: &str) -> CostMicros {
        let state = self.state.lock().expect("budget lock");
        state
            .tenants
            .get(tenant_id)
            .map(|t| t.reserved_micros)
            .unwrap_or(0)
    }

    pub fn open_reservation_count(&self) -> usize {
        self.state.lock().expect("budget lock").reservations.len()
    }
}

impl BudgetLedger for MemoryBudgetLedger {
    fn reserve(&self, request: &BudgetRequest) -> Result<BudgetLease, AiError> {
        if request.reserve_micros == 0 {
            return Err(AiError::invalid_request("budget reservation must be > 0"));
        }
        let mut state = self.state.lock().expect("budget lock");
        let tenant = state
            .tenants
            .entry(request.tenant_id.clone())
            .or_default();
        let projected = tenant
            .spent_micros
            .saturating_add(tenant.reserved_micros)
            .saturating_add(request.reserve_micros);
        if projected > request.budget_micros {
            return Err(AiError::new(
                error_codes::AI_BUDGET_EXCEEDED,
                format!(
                    "tenant `{}` budget exceeded (spent={}, reserved={}, request={}, budget={})",
                    request.tenant_id,
                    tenant.spent_micros,
                    tenant.reserved_micros,
                    request.reserve_micros,
                    request.budget_micros
                ),
            ));
        }
        tenant.reserved_micros = tenant
            .reserved_micros
            .saturating_add(request.reserve_micros);
        let reservation_id = state.next_id;
        state.next_id = state.next_id.saturating_add(1);
        state.reservations.insert(
            reservation_id,
            (request.tenant_id.clone(), request.reserve_micros),
        );
        Ok(BudgetLease {
            tenant_id: request.tenant_id.clone(),
            reservation_id,
            reserved_micros: request.reserve_micros,
        })
    }

    fn commit(&self, lease: BudgetLease, actual_micros: CostMicros) {
        let mut state = self.state.lock().expect("budget lock");
        if let Some((tenant_id, reserved)) = state.reservations.remove(&lease.reservation_id) {
            let tenant = state.tenants.entry(tenant_id).or_default();
            tenant.reserved_micros = tenant.reserved_micros.saturating_sub(reserved);
            tenant.spent_micros = tenant.spent_micros.saturating_add(actual_micros);
        }
    }

    fn release(&self, lease: BudgetLease) {
        let mut state = self.state.lock().expect("budget lock");
        if let Some((tenant_id, reserved)) = state.reservations.remove(&lease.reservation_id) {
            if let Some(tenant) = state.tenants.get_mut(&tenant_id) {
                tenant.reserved_micros = tenant.reserved_micros.saturating_sub(reserved);
            }
        }
    }

    fn spent_micros(&self, tenant_id: &str) -> CostMicros {
        let state = self.state.lock().expect("budget lock");
        state
            .tenants
            .get(tenant_id)
            .map(|t| t.spent_micros)
            .unwrap_or(0)
    }
}
