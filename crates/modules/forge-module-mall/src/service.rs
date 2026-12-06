//! Mall order flow: own-table insert then distribution.accrue (idempotent).

use forge_data::Executor;
use forge_kernel::core::{IdempotencyKey, ModuleContext};
use forge_module_distribution_api::{ApiError, DistributionService};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MallOrder {
    pub id: String,
    pub buyer_id: String,
    pub total_cents: i64,
    pub accrual_id: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryJob {
    pub idempotency_key: String,
    pub order_id: String,
    pub total_cents: i64,
}

/// Memory stand-in for job enqueue when accrue fails.
#[derive(Default)]
pub struct MemoryRetryQueue {
    jobs: Mutex<Vec<RetryJob>>,
}

impl MemoryRetryQueue {
    pub fn len(&self) -> usize {
        self.jobs.lock().expect("jobs").len()
    }

    pub fn is_empty(&self) -> bool {
        self.jobs.lock().expect("jobs").is_empty()
    }

    pub fn snapshot(&self) -> Vec<RetryJob> {
        self.jobs.lock().expect("jobs").clone()
    }

    fn enqueue(&self, job: RetryJob) {
        self.jobs.lock().expect("jobs").push(job);
    }
}

pub struct MallOrderService {
    distribution: Arc<dyn DistributionService>,
    /// Demo/test-only store when no Executor is bound. Product path never dual-writes.
    orders: Mutex<HashMap<String, MallOrder>>,
    retry: MemoryRetryQueue,
    db: Mutex<Option<Arc<dyn Executor>>>,
}

impl MallOrderService {
    pub fn new(distribution: Arc<dyn DistributionService>) -> Self {
        Self {
            distribution,
            orders: Mutex::new(HashMap::new()),
            retry: MemoryRetryQueue::default(),
            db: Mutex::new(None),
        }
    }

    pub fn set_db(&self, db: Arc<dyn Executor>) {
        *self.db.lock().expect("db") = Some(db);
    }

    pub fn order_count(&self) -> usize {
        self.orders.lock().expect("orders").len()
    }

    pub fn get(&self, order_id: &str) -> Option<MallOrder> {
        self.orders.lock().expect("orders").get(order_id).cloned()
    }

    pub fn retry_queue(&self) -> &MemoryRetryQueue {
        &self.retry
    }

    /// Demo/test-only memory path (no Executor). Not used by product Admin CRUD.
    pub fn create_order(
        &self,
        ctx: &ModuleContext,
        buyer_id: &str,
        total_cents: i64,
        order_id: Option<&str>,
    ) -> Result<MallOrder, String> {
        self.create_order_memory(ctx, buyer_id, total_cents, order_id)
    }

    /// Product path: single write to `mall_order` when an Executor is bound.
    /// Without a DB, falls back to the demo memory store (tests only).
    pub async fn create_order_async(
        &self,
        ctx: &ModuleContext,
        buyer_id: &str,
        total_cents: i64,
        order_id: Option<&str>,
    ) -> Result<MallOrder, String> {
        let db = self.db.lock().expect("db").clone();
        match db {
            Some(db) => {
                self.create_order_pg(ctx, &db, buyer_id, total_cents, order_id)
                    .await
            }
            None => self.create_order_memory(ctx, buyer_id, total_cents, order_id),
        }
    }

    async fn create_order_pg(
        &self,
        ctx: &ModuleContext,
        db: &Arc<dyn Executor>,
        buyer_id: &str,
        total_cents: i64,
        order_id: Option<&str>,
    ) -> Result<MallOrder, String> {
        validate_order_input(buyer_id, total_cents)?;
        let id = order_id
            .map(|s| s.to_string())
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        let key = IdempotencyKey::new(format!("order:{id}")).map_err(|e| e.to_string())?;
        let accrual_id = match self.distribution.accrue(ctx, &key, &id, total_cents) {
            Ok(accrual) => Some(accrual.as_str().to_string()),
            Err(e) => {
                self.retry.enqueue(RetryJob {
                    idempotency_key: format!("order:{id}"),
                    order_id: id.clone(),
                    total_cents,
                });
                return Err(map_api(e));
            }
        };

        crate::pg::upsert_order(db, &id, buyer_id, total_cents, accrual_id.as_deref()).await?;

        Ok(MallOrder {
            id,
            buyer_id: buyer_id.to_string(),
            total_cents,
            accrual_id,
            status: "open".into(),
        })
    }

    fn create_order_memory(
        &self,
        ctx: &ModuleContext,
        buyer_id: &str,
        total_cents: i64,
        order_id: Option<&str>,
    ) -> Result<MallOrder, String> {
        validate_order_input(buyer_id, total_cents)?;

        let id = order_id
            .map(|s| s.to_string())
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        {
            let mut store = self.orders.lock().expect("orders");
            if let Some(existing) = store.get(&id) {
                let key = IdempotencyKey::new(format!("order:{id}")).map_err(|e| e.to_string())?;
                match self
                    .distribution
                    .accrue(ctx, &key, &id, existing.total_cents)
                {
                    Ok(accrual) => {
                        let mut updated = existing.clone();
                        updated.accrual_id = Some(accrual.as_str().to_string());
                        store.insert(id.clone(), updated.clone());
                        return Ok(updated);
                    }
                    Err(e) => {
                        self.retry.enqueue(RetryJob {
                            idempotency_key: format!("order:{id}"),
                            order_id: id.clone(),
                            total_cents: existing.total_cents,
                        });
                        return Err(format!("accrue retry failed: {e}"));
                    }
                }
            }
            store.insert(
                id.clone(),
                MallOrder {
                    id: id.clone(),
                    buyer_id: buyer_id.to_string(),
                    total_cents,
                    accrual_id: None,
                    status: "open".into(),
                },
            );
        }

        let key = IdempotencyKey::new(format!("order:{id}")).map_err(|e| e.to_string())?;
        match self.distribution.accrue(ctx, &key, &id, total_cents) {
            Ok(accrual) => {
                let mut store = self.orders.lock().expect("orders");
                let order = store.get_mut(&id).expect("order inserted");
                order.accrual_id = Some(accrual.as_str().to_string());
                Ok(order.clone())
            }
            Err(e) => {
                self.retry.enqueue(RetryJob {
                    idempotency_key: format!("order:{id}"),
                    order_id: id.clone(),
                    total_cents,
                });
                Err(map_api(e))
            }
        }
    }

    /// Expose last plan commission for tests (via distribution contract only).
    pub fn plan_commission_bps(
        &self,
        ctx: &ModuleContext,
        buyer_id: &str,
        total_cents: i64,
    ) -> Result<u32, String> {
        self.distribution
            .plan_for(ctx, buyer_id, total_cents)
            .map(|p| p.commission_bps)
            .map_err(map_api)
    }
}

fn validate_order_input(buyer_id: &str, total_cents: i64) -> Result<(), String> {
    if buyer_id.trim().is_empty() {
        return Err("buyer_id required".into());
    }
    if total_cents < 0 {
        return Err("total_cents must be >= 0".into());
    }
    Ok(())
}

fn map_api(e: ApiError) -> String {
    e.to_string()
}
