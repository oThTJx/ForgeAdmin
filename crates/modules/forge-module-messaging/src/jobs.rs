//! Async channel delivery, fan-out, redispatch, and idempotency GC jobs.

use crate::idempotency::{IdempotencyStore, JOB_IDEMPOTENCY_GC};
use crate::publisher::MessagingService;
use forge_jobs::{JobDefinition, JobHandler, JobInvokeContext};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const IDEMPOTENCY_RETENTION_SECS: u64 = 30 * 24 * 60 * 60;

/// Async campaign recipient fan-out job name.
pub const JOB_FANOUT: &str = "messaging.fanout";
/// Per-delivery send job (DB owns retries — queue must not retry).
pub const JOB_DELIVER: &str = "messaging.deliver";
/// Periodic sweeper for due / lease / stalled fan-out work.
pub const JOB_REDISPATCH: &str = "messaging.redispatch";

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn deliver_definition() -> JobDefinition {
    JobDefinition::new(JOB_DELIVER)
        .permission("messaging.delivery.read")
        .max_attempts(1)
        .retryable(false)
}

pub struct DeliverJob {
    publisher: Arc<MessagingService>,
}

impl DeliverJob {
    pub fn new(publisher: Arc<MessagingService>) -> Self {
        Self { publisher }
    }
}

impl JobHandler for DeliverJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> forge_jobs::JobFuture<'a> {
        Box::pin(async move {
            let delivery_id = ctx
                .payload
                .get("delivery_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| forge_jobs::JobError::Message("delivery_id required".into()))?;
            self.publisher
                .deliver_once(delivery_id)
                .await
                .map_err(|e| forge_jobs::JobError::Message(e.to_string()))?;
            Ok(json!({ "status": "ok", "delivery_id": delivery_id }))
        })
    }
}

pub fn fanout_definition() -> JobDefinition {
    JobDefinition::new(JOB_FANOUT)
        .permission("messaging.campaign.send")
        .max_attempts(1)
        .retryable(false)
}

pub struct FanoutJob {
    publisher: Arc<MessagingService>,
}

impl FanoutJob {
    pub fn new(publisher: Arc<MessagingService>) -> Self {
        Self { publisher }
    }
}

impl JobHandler for FanoutJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> forge_jobs::JobFuture<'a> {
        Box::pin(async move {
            let campaign_id = ctx
                .payload
                .get("campaign_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| forge_jobs::JobError::Message("campaign_id required".into()))?;
            let more = self
                .publisher
                .process_fanout_tick(campaign_id)
                .await
                .map_err(|e| forge_jobs::JobError::Message(e.to_string()))?;
            if more {
                self.publisher
                    .enqueue_fanout_for_job(campaign_id)
                    .await
                    .map_err(forge_jobs::JobError::Message)?;
            }
            Ok(json!({
                "campaign_id": campaign_id,
                "more": more,
            }))
        })
    }
}

pub fn redispatch_definition() -> JobDefinition {
    JobDefinition::new(JOB_REDISPATCH)
        .permission("messaging.delivery.read")
        .max_attempts(1)
        .retryable(false)
}

pub struct RedispatchJob {
    publisher: Arc<MessagingService>,
}

impl RedispatchJob {
    pub fn new(publisher: Arc<MessagingService>) -> Self {
        Self { publisher }
    }
}

impl JobHandler for RedispatchJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> forge_jobs::JobFuture<'a> {
        Box::pin(async move {
            self.publisher
                .redispatch_once()
                .await
                .map_err(|e| forge_jobs::JobError::Message(e.to_string()))
        })
    }
}

pub fn idempotency_gc_definition() -> JobDefinition {
    JobDefinition::new(JOB_IDEMPOTENCY_GC)
        .permission("messaging.delivery.read")
        .max_attempts(1)
        .retryable(false)
}

pub struct IdempotencyGcJob {
    store: Arc<dyn IdempotencyStore>,
}

impl IdempotencyGcJob {
    pub fn new(store: Arc<dyn IdempotencyStore>) -> Self {
        Self { store }
    }
}

impl JobHandler for IdempotencyGcJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> forge_jobs::JobFuture<'a> {
        Box::pin(async move {
            let now = unix_now();
            let cutoff = now.saturating_sub(IDEMPOTENCY_RETENTION_SECS);
            let purged = self
                .store
                .purge_before(cutoff)
                .await
                .map_err(forge_jobs::JobError::Message)?;
            Ok(json!({ "purged": purged, "cutoff": cutoff }))
        })
    }
}

#[allow(dead_code)]
fn _touch_value() -> Value {
    json!({})
}
