//! Async channel delivery job.

use crate::campaign::CampaignStore;
use crate::channels::LogSmsTransport;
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
    pub fn new(campaigns: Arc<dyn CampaignStore>, email: Arc<dyn EmailTransport>) -> Self {
        Self {
            campaigns,
            email,
            sms: Arc::new(LogSmsTransport),
        }
    }
}

impl JobHandler for DeliverJob {
    fn invoke<'a>(
        &'a self,
        ctx: JobInvokeContext<'a>,
    ) -> forge_jobs::JobFuture<'a> {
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
            // Look up delivery by listing — MVP; production would get_by_id.
            let (rows, _) = self
                .campaigns
                .list_deliveries(None, 0, 500)
                .await
                .map_err(|e| forge_jobs::JobError::Message(e))?;
            let row = rows
                .into_iter()
                .find(|d| d.id == delivery_id)
                .ok_or_else(|| forge_jobs::JobError::Message("delivery not found".into()))?;
            let attempts = row.attempts.saturating_add(1);
            let result = match row.channel.as_str() {
                "email" => {
                    let to = row.address.clone().unwrap_or_else(|| row.user_id.clone());
                    self.email.send(&to, title, body).await
                }
                "sms" => {
                    let to = row.address.clone().unwrap_or_else(|| row.user_id.clone());
                    self.sms.send(&to, body).await
                }
                other => Err(forge_module_messaging_api::ApiError::Invalid(format!(
                    "unsupported channel {other}"
                ))),
            };
            let now = unix_now();
            match result {
                Ok(()) => {
                    self.campaigns
                        .update_delivery_status(delivery_id, "sent", None, attempts, now)
                        .await
                        .map_err(|e| forge_jobs::JobError::Message(e))?;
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
                        .map_err(|e| forge_jobs::JobError::Message(e))?;
                    Err(forge_jobs::JobError::Message(e.to_string()))
                }
            }
        })
    }
}

/// Keep Value import used for Ok payload typing clarity.
#[allow(dead_code)]
fn _touch_value() -> Value {
    json!({})
}
