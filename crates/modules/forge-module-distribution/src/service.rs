//! In-memory DistributionService (provider-owned tx / idempotency).

use forge_kernel::core::{ActorKind, IdempotencyKey, ModuleContext};
use forge_module_distribution_api::{
    AccrualId, ApiError, DistributionAccruedV1, DistributionHook, DistributionHooks,
    DistributionPlan, DistributionService, DEFAULT_BASE_BPS, EVENT_ACCRUED_V1,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Debug, Clone)]
#[allow(dead_code)] // retained for store fidelity / future reads
struct AccrualRow {
    id: AccrualId,
    order_id: String,
    total_cents: i64,
    commission_bps: u32,
}

/// In-memory / demo store for unit tests and capability paths without a DB.
///
/// Product Admin hosts persist accruals in `distribution_accrual` via
/// [`crate::pg`] + `TableResourceProvider`. Prefer the PG path for product loops.
pub struct MemoryDistributionService {
    hooks: Mutex<DistributionHooks>,
    by_key: Mutex<HashMap<String, AccrualRow>>,
    /// Stand-in outbox rows (`distribution.accrued` v1) until host PG outbox append.
    outbox: Mutex<Vec<DistributionAccruedV1>>,
}

impl MemoryDistributionService {
    pub fn new() -> Self {
        Self {
            hooks: Mutex::new(DistributionHooks::default()),
            by_key: Mutex::new(HashMap::new()),
            outbox: Mutex::new(Vec::new()),
        }
    }

    pub fn set_hooks(&self, hooks: DistributionHooks) {
        *self.hooks.lock().expect("hooks") = hooks;
    }

    pub fn accrual_count(&self) -> usize {
        self.by_key.lock().expect("store").len()
    }

    pub fn outbox_events(&self) -> Vec<DistributionAccruedV1> {
        self.outbox.lock().expect("outbox").clone()
    }

    fn authorize(&self, ctx: &ModuleContext) -> Result<(), ApiError> {
        match &ctx.actor {
            ActorKind::User => {
                if ctx
                    .identity
                    .user_id
                    .as_ref()
                    .map(|s| !s.is_empty())
                    .unwrap_or(false)
                {
                    Ok(())
                } else {
                    Err(ApiError::Forbidden)
                }
            }
            ActorKind::System { .. } | ActorKind::Job | ActorKind::Agent => Ok(()),
        }
    }

    fn resolve_bps(&self, total_cents: i64) -> u32 {
        let hooks = self.hooks.lock().expect("hooks");
        let mut items: Vec<&Arc<dyn DistributionHook>> = hooks.iter().collect();
        items.sort_by(|a, b| {
            a.priority()
                .cmp(&b.priority())
                .then_with(|| a.code().cmp(b.code()))
        });
        let mut bps = DEFAULT_BASE_BPS;
        for hook in items {
            bps = hook.commission_bps(total_cents, bps);
        }
        bps
    }
}

impl Default for MemoryDistributionService {
    fn default() -> Self {
        Self::new()
    }
}

impl DistributionService for MemoryDistributionService {
    fn plan_for(
        &self,
        ctx: &ModuleContext,
        buyer_id: &str,
        total_cents: i64,
    ) -> Result<DistributionPlan, ApiError> {
        self.authorize(ctx)?;
        if buyer_id.trim().is_empty() {
            return Err(ApiError::Invalid("buyer_id required".into()));
        }
        if total_cents < 0 {
            return Err(ApiError::Invalid("total_cents must be >= 0".into()));
        }
        Ok(DistributionPlan {
            buyer_id: buyer_id.to_string(),
            total_cents,
            commission_bps: self.resolve_bps(total_cents),
        })
    }

    fn accrue(
        &self,
        ctx: &ModuleContext,
        key: &IdempotencyKey,
        order_id: &str,
        total_cents: i64,
    ) -> Result<AccrualId, ApiError> {
        self.authorize(ctx)?;
        if order_id.trim().is_empty() {
            return Err(ApiError::Invalid("order_id required".into()));
        }
        if total_cents < 0 {
            return Err(ApiError::Invalid("total_cents must be >= 0".into()));
        }

        let mut store = self.by_key.lock().expect("store");
        if let Some(existing) = store.get(key.as_str()) {
            return Ok(existing.id.clone());
        }

        let bps = self.resolve_bps(total_cents);
        let id = AccrualId(Uuid::new_v4().to_string());
        store.insert(
            key.as_str().to_string(),
            AccrualRow {
                id: id.clone(),
                order_id: order_id.to_string(),
                total_cents,
                commission_bps: bps,
            },
        );
        drop(store);

        // Provider-owned publish: memory outbox records `distribution.accrued` v1.
        let _ = EVENT_ACCRUED_V1;
        self.outbox
            .lock()
            .expect("outbox")
            .push(DistributionAccruedV1 {
                accrual_id: id.as_str().to_string(),
                order_id: order_id.to_string(),
                bps,
            });

        Ok(id)
    }
}

/// Default pure hook: keep base bps (1000).
pub struct DefaultCommissionHook;

impl DistributionHook for DefaultCommissionHook {
    fn code(&self) -> &'static str {
        "distribution.default"
    }

    fn commission_bps(&self, _total_cents: i64, base_bps: u32) -> u32 {
        base_bps
    }
}
