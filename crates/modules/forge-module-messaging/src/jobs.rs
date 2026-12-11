//! Async channel delivery, fan-out, and idempotency GC jobs.

use crate::campaign::CampaignStore;
use crate::idempotency::{IdempotencyStore, JOB_IDEMPOTENCY_GC};
use crate::publisher::MessagingService;
use forge_jobs::{JobDefinition, JobHandler, JobInvokeContext};
use forge_module_messaging_api::{EmailTransport, SmsTransport};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const IDEMPOTENCY_RETENTION_SECS: u64 = 30 * 24 * 60 * 60;

/// Async campaign recipient fan-out job name.
pub const JOB_FANOUT: &str = "messaging.fanout";

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn deliver_definition() -> JobDefinition {
    JobDefinition::new("messaging.deliver")
        .permission("messaging.delivery.read")
        .max_attempts(5)
        .retryable(true)
}

pub struct DeliverJob {
    campaigns: Arc<dyn CampaignStore>,
    email: Arc<dyn EmailTransport>,
    sms: Arc<dyn SmsTransport>,
}

impl DeliverJob {
    pub fn new(
        campaigns: Arc<dyn CampaignStore>,
        email: Arc<dyn EmailTransport>,
        sms: Arc<dyn SmsTransport>,
    ) -> Self {
        Self {
            campaigns,
            email,
            sms,
        }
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
            let title = ctx
                .payload
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Notification");
            let body = ctx
                .payload
                .get("body")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let row = self
                .campaigns
                .get_delivery(delivery_id)
                .await
                .map_err(forge_jobs::JobError::Message)?
                .ok_or_else(|| forge_jobs::JobError::Message("delivery not found".into()))?;
            let attempts = row.attempts.saturating_add(1);
            let now = unix_now();

            let channel = if row.channel == "sms" {
                forge_module_messaging_api::Channel::Sms
            } else {
                forge_module_messaging_api::Channel::Email
            };
            let sender = match channel {
                forge_module_messaging_api::Channel::Sms => self.sms.sender(),
                _ => self.email.sender(),
            };
            if !sender.configured {
                let reason = sender
                    .reason
                    .unwrap_or_else(|| format!("{} channel is not configured", sender.driver));
                self.campaigns
                    .update_delivery_status(
                        delivery_id,
                        "failed",
                        Some(reason.clone()),
                        attempts,
                        now,
                    )
                    .await
                    .map_err(forge_jobs::JobError::Message)?;
                forge_web_axum::record_domain_failure(forge_web_axum::DOMAIN_DELIVERY);
                return Err(forge_jobs::JobError::Message(reason));
            }

            let Some(address) = row.address.as_deref().filter(|s| !s.trim().is_empty()) else {
                let err = format!("missing address for {} delivery", row.channel);
                self.campaigns
                    .update_delivery_status(delivery_id, "failed", Some(err.clone()), attempts, now)
                    .await
                    .map_err(forge_jobs::JobError::Message)?;
                forge_web_axum::record_domain_failure(forge_web_axum::DOMAIN_DELIVERY);
                return Err(forge_jobs::JobError::Message(err));
            };

            let result = match channel {
                forge_module_messaging_api::Channel::Email => {
                    let message = forge_module_messaging_api::EmailMessage {
                        to: address.to_string(),
                        subject: title.to_string(),
                        text: body.to_string(),
                        html: None,
                        reply_to: None,
                        list_unsubscribe: None,
                        auto_submitted: false,
                        message_id: None,
                    };
                    self.email.send(&message).await
                }
                _ => Err(forge_module_messaging_api::SendError::new(
                    forge_module_messaging_api::SendErrorClass::Permanent,
                    "SMS campaign requires a provider template mapping",
                )),
            };
            match result {
                Ok(_) => {
                    self.campaigns
                        .update_delivery_status(delivery_id, "sent", None, attempts, now)
                        .await
                        .map_err(forge_jobs::JobError::Message)?;
                    Ok(json!({ "status": "sent", "delivery_id": delivery_id }))
                }
                Err(e) => {
                    self.campaigns
                        .update_delivery_status(
                            delivery_id,
                            "failed",
                            Some(e.to_string()),
                            attempts,
                            now,
                        )
                        .await
                        .map_err(forge_jobs::JobError::Message)?;
                    forge_web_axum::record_domain_failure(forge_web_axum::DOMAIN_DELIVERY);
                    Err(forge_jobs::JobError::Message(e.to_string()))
                }
            }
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
