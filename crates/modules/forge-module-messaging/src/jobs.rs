//! Async channel delivery job.

use crate::campaign::CampaignStore;
use forge_jobs::{JobDefinition, JobHandler, JobInvokeContext};
use forge_module_messaging_api::{EmailTransport, SmsTransport};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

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

            if row.channel == "sms" && !self.sms.enabled() {
                let reason = self
                    .sms
                    .disabled_reason()
                    .unwrap_or("SMS channel disabled")
                    .to_string();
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

            let result = match row.channel.as_str() {
                "email" => self.email.send(address, title, body).await,
                "sms" => self.sms.send(address, body).await,
                other => Err(forge_module_messaging_api::ApiError::Invalid(format!(
                    "unsupported channel {other}"
                ))),
            };
            match result {
                Ok(()) => {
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

#[allow(dead_code)]
fn _touch_value() -> Value {
    json!({})
}
