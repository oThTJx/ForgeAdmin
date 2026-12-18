//! Webhook signing, retry backoff, dead-letter handling and delivery
//! idempotency (W8-2).
//!
//! Signatures are HMAC-SHA256 over the raw payload. A delivery is identified by
//! its event id, so re-delivering the same event is effective exactly once; a
//! delivery that cannot be verified goes to the dead-letter list rather than
//! being retried forever.

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::BTreeMap;

type HmacSha256 = Hmac<Sha256>;

/// Upper bound for one retry delay (1 hour).
pub const MAX_BACKOFF_SECS: u64 = 3_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryState {
    Pending,
    Dead,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookDelivery {
    pub id: String,
    pub endpoint: String,
    pub payload: String,
    pub attempts: u32,
    pub next_attempt_unix: u64,
    pub state: DeliveryState,
}

pub fn sign(payload: &[u8], secret: &[u8]) -> String {
    let mut mac = HmacSha256::new_from_slice(secret).expect("hmac accepts any key length");
    mac.update(payload);
    hex::encode(mac.finalize().into_bytes())
}

/// Constant-time-ish comparison over the hex signature.
pub fn verify(payload: &[u8], secret: &[u8], signature: &str) -> bool {
    let expected = sign(payload, secret);
    if expected.len() != signature.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in expected.as_bytes().iter().zip(signature.as_bytes()) {
        diff |= a ^ b;
    }
    diff == 0
}

/// Exponential backoff: 2^attempts seconds, capped.
pub fn next_attempt(attempts: u32) -> u64 {
    if attempts >= 12 {
        return MAX_BACKOFF_SECS;
    }
    1u64.checked_shl(attempts)
        .unwrap_or(MAX_BACKOFF_SECS)
        .min(MAX_BACKOFF_SECS)
}

/// Count a failed attempt; returns the next attempt timestamp.
pub fn record_failure(
    delivery: &mut WebhookDelivery,
    now_unix: u64,
    max_attempts: u32,
) -> Result<u64, String> {
    if delivery.state == DeliveryState::Dead {
        return Err("webhook_delivery_dead".to_string());
    }
    delivery.attempts = delivery.attempts.saturating_add(1);
    if delivery.attempts >= max_attempts {
        delivery.state = DeliveryState::Dead;
        delivery.next_attempt_unix = 0;
        return Ok(0);
    }
    let next = now_unix.saturating_add(next_attempt(delivery.attempts));
    delivery.next_attempt_unix = next;
    Ok(next)
}

#[derive(Debug, Default)]
pub struct WebhookStore {
    pending: BTreeMap<String, WebhookDelivery>,
    dead: BTreeMap<String, WebhookDelivery>,
}

impl WebhookStore {
    /// Returns `false` when this event id was already queued (replay).
    pub fn enqueue(&mut self, delivery: WebhookDelivery) -> bool {
        if self.pending.contains_key(&delivery.id) || self.dead.contains_key(&delivery.id) {
            return false;
        }
        self.pending.insert(delivery.id.clone(), delivery);
        true
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    pub fn dead(&self) -> Vec<&WebhookDelivery> {
        self.dead.values().collect()
    }

    /// Move one delivery to the dead-letter list (verification failure or
    /// exhausted retries).
    pub fn dead_letter(&mut self, id: &str) -> bool {
        let Some(mut delivery) = self.pending.remove(id) else {
            return false;
        };
        delivery.state = DeliveryState::Dead;
        self.dead.insert(id.to_string(), delivery);
        true
    }

    pub fn take_due(&mut self, now_unix: u64, limit: usize) -> Vec<WebhookDelivery> {
        let mut due: Vec<WebhookDelivery> = self
            .pending
            .values()
            .filter(|delivery| delivery.next_attempt_unix <= now_unix)
            .cloned()
            .collect();
        due.sort_by_key(|delivery| delivery.next_attempt_unix);
        due.truncate(limit);
        due
    }
}

pub type WebhookFuture<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, String>> + Send + 'a>>;

/// Queue seam used by the delivery worker.
pub trait WebhookQueue: Send + Sync {
    fn due<'a>(
        &'a mut self,
        now_unix: u64,
        limit: usize,
    ) -> WebhookFuture<'a, Vec<WebhookDelivery>>;
    fn next<'a>(
        &'a mut self,
        id: &'a str,
        now_unix: u64,
        max_attempts: u32,
    ) -> WebhookFuture<'a, WebhookDelivery>;
    fn complete<'a>(&'a mut self, id: &'a str) -> WebhookFuture<'a, ()>;
}

impl WebhookQueue for WebhookStore {
    fn due<'a>(
        &'a mut self,
        now_unix: u64,
        limit: usize,
    ) -> WebhookFuture<'a, Vec<WebhookDelivery>> {
        Box::pin(async move { Ok(self.take_due(now_unix, limit)) })
    }

    fn next<'a>(
        &'a mut self,
        id: &'a str,
        now_unix: u64,
        max_attempts: u32,
    ) -> WebhookFuture<'a, WebhookDelivery> {
        Box::pin(async move {
            let Some(delivery) = self.pending.get_mut(id) else {
                return Err(format!("webhook delivery not found: {id}"));
            };
            record_failure(delivery, now_unix, max_attempts)?;
            let delivery = delivery.clone();
            if delivery.state == DeliveryState::Dead {
                self.dead.insert(
                    id.to_string(),
                    self.pending.remove(id).expect("pending row"),
                );
            }
            Ok(delivery)
        })
    }

    fn complete<'a>(&'a mut self, id: &'a str) -> WebhookFuture<'a, ()> {
        Box::pin(async move {
            self.pending.remove(id);
            Ok(())
        })
    }
}

/// Transport seam: send one signed payload.
pub trait WebhookTransport: Send + Sync {
    fn deliver<'a>(
        &'a self,
        delivery: &'a WebhookDelivery,
        signature: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>>;
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WebhookRunReport {
    pub delivered: usize,
    pub retried: usize,
    pub dead: usize,
}

#[derive(Debug, Clone)]
pub struct WebhookWorker {
    secret: Vec<u8>,
    max_attempts: u32,
    batch: usize,
}

impl WebhookWorker {
    pub fn new(secret: Vec<u8>, max_attempts: u32, batch: usize) -> Self {
        Self {
            secret,
            max_attempts,
            batch,
        }
    }

    pub fn signature(&self, payload: &str) -> String {
        sign(payload.as_bytes(), &self.secret)
    }

    /// One pass: deliver everything due, back off failures, dead-letter at the
    /// attempt limit.
    pub async fn run_once<Q, T>(
        &self,
        queue: &mut Q,
        transport: &T,
        now_unix: u64,
    ) -> Result<WebhookRunReport, String>
    where
        Q: WebhookQueue,
        T: WebhookTransport,
    {
        let due = queue.due(now_unix, self.batch).await?;
        let mut report = WebhookRunReport::default();
        for delivery in due {
            let signature = self.signature(&delivery.payload);
            match transport.deliver(&delivery, &signature).await {
                Ok(()) => {
                    queue.complete(&delivery.id).await?;
                    report.delivered += 1;
                }
                Err(_) => {
                    let updated = queue
                        .next(&delivery.id, now_unix, self.max_attempts)
                        .await?;
                    if updated.state == DeliveryState::Dead {
                        report.dead += 1;
                    } else {
                        report.retried += 1;
                    }
                }
            }
        }
        Ok(report)
    }
}
