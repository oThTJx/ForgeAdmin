//! Typed application config — the single place that reads `FORGE_*` env vars.

use forge_plugin_storage::StorageConfig;
use forge_web::HttpListenConfig;
use std::time::Duration;

pub struct AppConfig {
    pub database_url: String,
    pub listen: HttpListenConfig,
    pub admin_password: String,
    pub storage: StorageConfig,
    pub trust_forwarded: bool,
    pub otlp_endpoint: Option<String>,
    pub session_ttl: Duration,
    pub captcha_required: bool,
    /// Optional Redis for sessions/captcha/lockout; Postgres stays authoritative.
    pub redis_url: Option<String>,
    /// When set, `GET /metrics?token=...` must match.
    pub metrics_token: Option<String>,
}

impl AppConfig {
    pub fn from_env() -> Result<Self, String> {
        let database_url = std::env::var("FORGE_DATABASE_URL").map_err(|_| {
            "FORGE_DATABASE_URL is required (Postgres), e.g. postgres://postgres:postgres@127.0.0.1:5432/forge".to_string()
        })?;
        if database_url.trim().is_empty() {
            return Err("FORGE_DATABASE_URL is empty".into());
        }

        let listen = HttpListenConfig::from_env_or("127.0.0.1", 3020)?;

        let admin_password =
            std::env::var("FORGE_ADMIN_PASSWORD").unwrap_or_else(|_| "admin123".into());

        let storage = StorageConfig::from_env();
        if storage.max_bytes == 0 {
            return Err("FORGE_MAX_UPLOAD_BYTES must be > 0".into());
        }

        let trust_forwarded = std::env::var("FORGE_TRUST_FORWARDED").as_deref() == Ok("1");

        let otlp_endpoint = std::env::var("FORGE_OTLP_ENDPOINT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let session_secs = std::env::var("FORGE_SESSION_TTL_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| *n > 0)
            .unwrap_or(60 * 60 * 12);

        // Captcha is on unless explicitly disabled (`FORGE_CAPTCHA=off` / `0`).
        let captcha_required = std::env::var("FORGE_CAPTCHA")
            .map(|v| {
                !matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "off" | "0" | "false"
                )
            })
            .unwrap_or(true);

        let redis_url = std::env::var("FORGE_REDIS_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let metrics_token = std::env::var("FORGE_METRICS_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        Ok(Self {
            database_url,
            listen,
            admin_password,
            storage,
            trust_forwarded,
            otlp_endpoint,
            session_ttl: Duration::from_secs(session_secs),
            captcha_required,
            redis_url,
            metrics_token,
        })
    }

    /// Request body cap with room for base64/JSON overhead over the upload limit.
    pub fn max_body_bytes(&self) -> usize {
        self.storage.max_bytes.saturating_mul(2) + 256 * 1024
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_body_adds_base64_overhead() {
        let cfg = AppConfig {
            database_url: "postgres://x".into(),
            listen: HttpListenConfig::new("127.0.0.1", 1),
            admin_password: "x".into(),
            storage: StorageConfig {
                root: "/tmp".into(),
                max_bytes: 100,
                allowed_exts: vec![],
            },
            trust_forwarded: false,
            otlp_endpoint: None,
            session_ttl: Duration::from_secs(1),
            captcha_required: true,
            redis_url: None,
            metrics_token: None,
        };
        assert_eq!(cfg.max_body_bytes(), 100 * 2 + 256 * 1024);
    }
}
