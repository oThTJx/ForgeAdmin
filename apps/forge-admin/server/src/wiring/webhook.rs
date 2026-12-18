//! Webhook delivery worker wiring (W8-2b): HTTP transport + opt-in loop.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use forge_data_postgres::PgDatabase;
use forge_events::webhook::{WebhookDelivery, WebhookTransport, WebhookWorker};
use forge_events::webhook_pg::PgWebhookStore;

pub const SIGNATURE_HEADER: &str = "x-forge-signature";

pub fn signature_header_value(signature: &str) -> String {
    format!("sha256={signature}")
}

#[derive(Debug, Clone)]
pub struct WebhookWorkerConfig {
    pub secret: Vec<u8>,
    pub max_attempts: u32,
    pub batch: usize,
    pub interval: Duration,
    pub timeout: Duration,
}

impl WebhookWorkerConfig {
    /// `None` means "not configured": the worker stays off unless a secret is
    /// present, so a deployment never sends webhooks by accident.
    pub fn from_values(secret: Option<&str>, tuning: &[(&str, u32)]) -> Option<Self> {
        let secret = secret.map(str::trim).filter(|value| !value.is_empty())?;
        let tuning = |name: &str, fallback: u32| {
            tuning
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| *value)
                .filter(|value| *value > 0)
                .unwrap_or(fallback)
        };
        Some(Self {
            secret: secret.as_bytes().to_vec(),
            max_attempts: tuning("FORGE_WEBHOOK_MAX_ATTEMPTS", 5),
            batch: tuning("FORGE_WEBHOOK_BATCH", 20) as usize,
            interval: Duration::from_secs(tuning("FORGE_WEBHOOK_INTERVAL_SECS", 15) as u64),
            timeout: Duration::from_secs(tuning("FORGE_WEBHOOK_TIMEOUT_SECS", 10) as u64),
        })
    }

    pub fn from_env() -> Option<Self> {
        let secret = std::env::var("FORGE_WEBHOOK_SECRET").ok();
        let tuning: Vec<(&str, u32)> = [
            "FORGE_WEBHOOK_MAX_ATTEMPTS",
            "FORGE_WEBHOOK_BATCH",
            "FORGE_WEBHOOK_INTERVAL_SECS",
            "FORGE_WEBHOOK_TIMEOUT_SECS",
        ]
        .into_iter()
        .map(|name| {
            let value = std::env::var(name)
                .ok()
                .and_then(|raw| raw.trim().parse::<u32>().ok())
                .unwrap_or(0);
            (name, value)
        })
        .collect();
        Self::from_values(secret.as_deref(), &tuning)
    }
}

pub struct HttpWebhookTransport {
    client: reqwest::Client,
}

impl HttpWebhookTransport {
    pub fn new(timeout: Duration) -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(timeout)
                .build()
                .unwrap_or_default(),
        }
    }
}

impl WebhookTransport for HttpWebhookTransport {
    fn deliver<'a>(
        &'a self,
        delivery: &'a WebhookDelivery,
        signature: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            let response = self
                .client
                .post(&delivery.endpoint)
                .header(SIGNATURE_HEADER, signature_header_value(signature))
                .header("content-type", "application/json")
                .body(delivery.payload.clone())
                .send()
                .await
                .map_err(|error| error.to_string())?;
            if response.status().is_success() {
                Ok(())
            } else {
                Err(format!("webhook http {}", response.status().as_u16()))
            }
        })
    }
}

/// Start the delivery loop when configured. Returns whether it started.
pub fn spawn_if_configured(db: PgDatabase) -> bool {
    let Some(config) = WebhookWorkerConfig::from_env() else {
        return false;
    };
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        tracing::warn!("webhook worker not started: no async runtime");
        return false;
    };
    let transport = Arc::new(HttpWebhookTransport::new(config.timeout));
    let worker = WebhookWorker::new(config.secret.clone(), config.max_attempts, config.batch);
    let interval = config.interval;
    handle.spawn(async move {
        let mut store = PgWebhookStore::new(db);
        if let Err(error) = store.ensure_schema().await {
            tracing::warn!(%error, "webhook worker: schema unavailable");
            return;
        }
        let mut ticker = tokio::time::interval(interval);
        loop {
            ticker.tick().await;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|value| value.as_secs())
                .unwrap_or(0);
            match worker.run_once(&mut store, transport.as_ref(), now).await {
                Ok(report) if report.delivered + report.retried + report.dead > 0 => {
                    tracing::info!(
                        delivered = report.delivered,
                        retried = report.retried,
                        dead = report.dead,
                        "webhook pass"
                    );
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "webhook pass failed"),
            }
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_header_is_prefixed_and_stable() {
        assert_eq!(signature_header_value("abc123"), "sha256=abc123");
        assert_eq!(SIGNATURE_HEADER, "x-forge-signature");
    }

    #[test]
    fn worker_stays_off_without_a_secret() {
        assert!(WebhookWorkerConfig::from_values(None, &[]).is_none());
        assert!(WebhookWorkerConfig::from_values(Some("  "), &[]).is_none());
    }

    #[test]
    fn tuning_values_are_bounded_and_defaulted() {
        let config = WebhookWorkerConfig::from_values(
            Some("secret"),
            &[
                ("FORGE_WEBHOOK_MAX_ATTEMPTS", 2),
                ("FORGE_WEBHOOK_BATCH", 0),
                ("FORGE_WEBHOOK_INTERVAL_SECS", 30),
            ],
        )
        .expect("configured");
        assert_eq!(config.max_attempts, 2);
        // Zero is not a sensible batch/interval; the default applies.
        assert_eq!(config.batch, 20);
        assert_eq!(config.interval, Duration::from_secs(30));
        assert_eq!(config.timeout, Duration::from_secs(10));
    }
}
