//! Typed application config — the single place that reads `FORGE_*` env vars.
//!
//! Part of the library harness surface (`forge_admin_server::config`).

use crate::seed::BootstrapAccounts;
use forge_auth::validate_password;
use forge_kernel::runtime::ProcessRole;
use forge_module_storage::StorageConfig;
use forge_web_axum::{HttpListenConfig, OriginPolicy};
use http::Uri;
use std::str::FromStr;
use std::time::Duration;

/// Explicit non-secret sentinel accepted only by harness/test construction.
/// Never use this value via `from_env` product startup.
pub const TEST_ADMIN_PASSWORD: &str = "ForgeHarness-Test-Only-9f3a!";

/// Deployment tenancy mode (`FORGE_TENANT_MODE=single|multi`, ADR-031).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TenantMode {
    /// Always bind/stamp the reserved `default` tenant; still filters by tenant.
    #[default]
    Single,
    /// Resolve an effective tenant from the session binding; missing → fail closed.
    Multi,
}

impl TenantMode {
    /// Both `single` and `multi` enforce a concrete tenant on tenant-owned surfaces.
    pub fn enforces_tenant(self) -> bool {
        true
    }

    pub fn is_multi(self) -> bool {
        matches!(self, Self::Multi)
    }
}

/// How a process treats pending schema migrations (`FORGE_MIGRATION_MODE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MigrationMode {
    /// Apply pending migrations at startup, then verify (development default).
    #[default]
    Boot,
    /// Never write schema; refuse to start on pending migrations or drift.
    Verify,
    /// Skip migration checks (tests / external tooling).
    Off,
}

impl MigrationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Boot => "boot",
            Self::Verify => "verify",
            Self::Off => "off",
        }
    }
}

#[derive(Clone, Copy)]
enum EnvMode {
    Admin,
    Minimal,
}

pub struct AppConfig {
    /// Required for Admin and for Minimal worker/scheduler roles.
    pub database_url: Option<String>,
    pub listen: HttpListenConfig,
    pub admin_password: String,
    pub storage: StorageConfig,
    /// Deployment-owned root for the local bootstrap/provider.
    pub storage_local_root: std::path::PathBuf,
    /// HMAC key for same-origin local upload URLs.
    pub storage_upload_signing_key: Vec<u8>,
    pub trust_forwarded: bool,
    pub otlp_endpoint: Option<String>,
    pub session_ttl: Duration,
    /// Add the `Secure` attribute to the session cookie.
    pub cookie_secure: bool,
    pub captcha_required: bool,
    /// Optional Redis for sessions/captcha/lockout; Postgres stays authoritative.
    pub redis_url: Option<String>,
    /// When set, `GET /metrics` requires `Authorization: Bearer <token>`.
    /// Required for non-loopback binds.
    pub metrics_token: Option<String>,
    /// Serve `/docs` + `/openapi.json` (default: on for loopback, off otherwise).
    pub expose_docs: bool,
    /// Process role: which of HTTP / workers / scheduler this process starts.
    pub process_role: ProcessRole,
    /// Optional public base URL for absolute reverse links (`FORGE_PUBLIC_URL`).
    pub public_url: Option<String>,
    /// Outbox relay batch size (`FORGE_EVENT_RELAY_BATCH`, default 100, must be > 0).
    pub event_relay_batch: usize,
    /// Job worker idle sleep when the queue is empty (`FORGE_JOB_IDLE_MS`, default 1000).
    pub job_idle: Duration,
    /// Concurrent in-flight jobs per worker process (`FORGE_JOB_CONCURRENCY`, default 1).
    pub job_concurrency: usize,
    /// Worker liveness probe file (`FORGE_WORKER_PROBE_PATH`, default `.dev/worker.probe`).
    pub worker_probe_path: std::path::PathBuf,
    /// Browser WebSocket Origin policy (`FORGE_WS_ALLOWED_ORIGINS`; default same-origin).
    pub ws_origins: OriginPolicy,
    /// Run named seeders after migrations (`FORGE_RUN_SEEDS`, product default `1`).
    pub run_seeds: bool,
    /// Include orders/CRM demo sample rows (`FORGE_SEED_SAMPLES`, default `0`).
    pub seed_samples: bool,
    /// Force re-run when checksum changes (`FORGE_SEED_FORCE`, default `0`).
    pub seed_force: bool,
    /// Optional SMTP for messaging email channel (`FORGE_SMTP_HOST` + `FORGE_SMTP_FROM`).
    pub smtp: Option<forge_messaging_smtp::SmtpConfig>,
    /// MFA secret cipher / recovery pepper (`FORGE_MFA_PEPPER`). Required off loopback.
    pub mfa_pepper: Option<String>,
    /// API key HMAC pepper (`FORGE_API_KEY_PEPPER`). Required off loopback.
    pub api_key_pepper: Option<String>,
    /// Integrations vault cipher pepper (`FORGE_INTEGRATIONS_PEPPER`). Required off loopback.
    pub integrations_pepper: Option<String>,
    /// Verification HMAC/test-inbox cipher pepper (`FORGE_VERIFICATION_PEPPER`).
    pub verification_pepper: Option<String>,
    /// Marketing unsubscribe HMAC key (`FORGE_MESSAGING_UNSUBSCRIBE_KEY`).
    pub messaging_unsubscribe_key: Option<String>,
    /// Customer-assistant bearer-token signing secret (`FORGE_CUSTOMER_SESSION_SECRET`).
    pub customer_session_secret: Option<String>,
    /// Extra destinations allowed for template test-send
    /// (`FORGE_MESSAGING_TEST_SEND_ALLOW`, comma-separated emails).
    pub messaging_test_send_allow: Vec<String>,
    /// Explicit CORS origins for C-end browsers (`FORGE_MEMBER_CORS_ORIGINS`, comma-separated).
    pub member_cors_origins: Vec<String>,
    /// Default tenant stamped on C-end member registration / identity lookup
    /// (`FORGE_MEMBER_TENANT`; default `default`).
    pub member_tenant: String,
    /// Optional request header for per-request C-end tenant
    /// (`FORGE_MEMBER_TENANT_HEADER`, e.g. `x-forge-tenant`). Empty = disabled.
    pub member_tenant_header: Option<String>,
    /// When header mode is on, require the header (`FORGE_MEMBER_TENANT_HEADER_REQUIRED`
    /// or implied by `FORGE_TENANT_MODE=multi`).
    pub member_tenant_header_required: bool,
    /// Optional allowlist for resolved member tenants (`FORGE_MEMBER_TENANT_ALLOW`).
    pub member_tenant_allow: Vec<String>,
    /// WebAuthn RP id (`FORGE_WEBAUTHN_RP_ID`); default derived from origin host.
    pub webauthn_rp_id: Option<String>,
    /// Normalized WebAuthn origin (`FORGE_WEBAUTHN_ORIGIN` or the origin part of
    /// `FORGE_PUBLIC_URL`).
    pub webauthn_origin: Option<String>,
    /// Tenant row filter mode (`FORGE_TENANT_MODE`).
    pub tenant_mode: TenantMode,
    /// Bootstrap A/B identities + force-password-change (design §4.4).
    pub bootstrap: BootstrapAccounts,
    /// Schema migration policy (`FORGE_MIGRATION_MODE`).
    pub migration_mode: MigrationMode,
    /// Resource ids / id-prefixes allowed without `tenant_id`
    /// (`FORGE_TENANT_UNSCOPED_ALLOW`, comma-separated). Merged with
    /// [`default_tenant_unscoped_allow`].
    pub tenant_unscoped_allow: Vec<String>,
    /// Sell through a single seeded merchant (`FORGE_MALL_MODE=single`, default)
    /// instead of managing many merchants.
    pub mall_single_merchant: bool,
    /// Merchant id used by single-merchant mode (`FORGE_MALL_DEFAULT_MERCHANT`).
    pub mall_default_merchant: String,
}

impl AppConfig {
    pub fn from_env() -> Result<Self, String> {
        let role = resolve_process_role(
            std::env::var("FORGE_PROCESS_ROLE").ok().as_deref(),
            ProcessRole::All,
        )?;
        Self::from_env_for_role(role)
    }

    /// Load Admin config with an already-resolved process role.
    pub fn from_env_for_role(role: ProcessRole) -> Result<Self, String> {
        Self::from_env_with(EnvMode::Admin, role)
    }

    /// Load config for a Minimal profile. Database is optional unless `role` needs workers.
    pub fn from_env_minimal(role: ProcessRole) -> Result<Self, String> {
        Self::from_env_with(EnvMode::Minimal, role)
    }

    fn from_env_with(mode: EnvMode, process_role: ProcessRole) -> Result<Self, String> {
        let database_url = match mode {
            EnvMode::Admin => {
                let database_url = std::env::var("FORGE_DATABASE_URL").map_err(|_| {
                    "FORGE_DATABASE_URL is required (Postgres), e.g. postgres://postgres:postgres@127.0.0.1:5432/forge".to_string()
                })?;
                if database_url.trim().is_empty() {
                    return Err("FORGE_DATABASE_URL is empty".into());
                }
                Some(database_url)
            }
            EnvMode::Minimal => {
                let raw = std::env::var("FORGE_DATABASE_URL").ok();
                let trimmed = raw
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());
                if (process_role.starts_workers() || process_role.starts_scheduler())
                    && trimmed.is_none()
                {
                    return Err("FORGE_DATABASE_URL is required for worker/scheduler roles".into());
                }
                trimmed
            }
        };

        let listen = HttpListenConfig::from_env_or("127.0.0.1", 3020)?;
        let loopback = is_loopback_host(&listen.host);

        let admin_password = match mode {
            EnvMode::Admin => {
                let admin_password = std::env::var("FORGE_ADMIN_PASSWORD")
                    .map_err(|_| {
                        "FORGE_ADMIN_PASSWORD is required (no default). Set a strong seed password for the admin user."
                            .to_string()
                    })?
                    .trim()
                    .to_string();
                if admin_password.is_empty() {
                    return Err("FORGE_ADMIN_PASSWORD is empty".into());
                }
                if !loopback && is_placeholder_secret(&admin_password) {
                    return Err(
                        "FORGE_ADMIN_PASSWORD still contains a placeholder value; choose a stronger secret"
                            .into(),
                    );
                }
                validate_password(&admin_password)?;
                admin_password
            }
            EnvMode::Minimal => {
                // Unused by minimal hosts; allow absence.
                std::env::var("FORGE_ADMIN_PASSWORD")
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "unused-minimal-host".into())
            }
        };

        let storage = StorageConfig::from_env()?;
        let storage_local_root = std::env::var("FORGE_STORAGE_LOCAL_ROOT")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "./data/files".into())
            .into();
        let storage_upload_signing_key = parse_storage_signing_key(
            std::env::var("FORGE_STORAGE_UPLOAD_SIGNING_KEY")
                .ok()
                .as_deref(),
            loopback,
        )?;

        let trust_forwarded = parse_env_bool(
            std::env::var("FORGE_TRUST_FORWARDED").ok().as_deref(),
            false,
            "FORGE_TRUST_FORWARDED",
        )?;

        let otlp_endpoint = std::env::var("FORGE_OTLP_ENDPOINT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let session_ttl =
            parse_session_ttl(std::env::var("FORGE_SESSION_TTL_SECS").ok().as_deref())?;

        let captcha_required = parse_env_bool(
            std::env::var("FORGE_CAPTCHA").ok().as_deref(),
            true,
            "FORGE_CAPTCHA",
        )?;

        let redis_url = std::env::var("FORGE_REDIS_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let metrics_token = std::env::var("FORGE_METRICS_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if !loopback {
            if let Some(token) = metrics_token.as_deref() {
                validate_secret(token, "FORGE_METRICS_TOKEN", 24)?;
            }
        }

        if !loopback && metrics_token.is_none() {
            return Err(
                "FORGE_METRICS_TOKEN is required when binding a non-loopback address".into(),
            );
        }

        let expose_docs = parse_env_bool(
            std::env::var("FORGE_EXPOSE_DOCS").ok().as_deref(),
            loopback,
            "FORGE_EXPOSE_DOCS",
        )?;

        let public_url = match std::env::var("FORGE_PUBLIC_URL") {
            Ok(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    validate_public_url(trimmed)?;
                    Some(trimmed.to_string())
                }
            }
            Err(_) => None,
        };
        let cookie_secure = parse_cookie_secure(
            std::env::var("FORGE_COOKIE_SECURE").ok().as_deref(),
            public_url.as_deref(),
        )?;

        let event_relay_batch =
            parse_event_relay_batch(std::env::var("FORGE_EVENT_RELAY_BATCH").ok().as_deref())?;
        let job_idle = parse_job_idle_ms(std::env::var("FORGE_JOB_IDLE_MS").ok().as_deref())?;
        let job_concurrency =
            parse_job_concurrency(std::env::var("FORGE_JOB_CONCURRENCY").ok().as_deref())?;
        let worker_probe_path = std::env::var("FORGE_WORKER_PROBE_PATH")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(".dev/worker.probe"));

        let ws_origins =
            parse_ws_allowed_origins(std::env::var("FORGE_WS_ALLOWED_ORIGINS").ok().as_deref())?;

        let run_seeds = parse_env_bool(
            std::env::var("FORGE_RUN_SEEDS").ok().as_deref(),
            matches!(mode, EnvMode::Admin),
            "FORGE_RUN_SEEDS",
        )?;
        let seed_samples = parse_env_bool(
            std::env::var("FORGE_SEED_SAMPLES").ok().as_deref(),
            false,
            "FORGE_SEED_SAMPLES",
        )?;
        let seed_force = parse_env_bool(
            std::env::var("FORGE_SEED_FORCE").ok().as_deref(),
            false,
            "FORGE_SEED_FORCE",
        )?;
        let smtp = forge_messaging_smtp::SmtpConfig::from_env()?;

        let mfa_pepper = optional_env_secret("FORGE_MFA_PEPPER");
        let api_key_pepper = optional_env_secret("FORGE_API_KEY_PEPPER");
        let integrations_pepper = optional_env_secret("FORGE_INTEGRATIONS_PEPPER");
        let verification_pepper = optional_env_secret("FORGE_VERIFICATION_PEPPER");
        let messaging_unsubscribe_key = optional_env_secret("FORGE_MESSAGING_UNSUBSCRIBE_KEY");
        let customer_session_secret = optional_env_secret("FORGE_CUSTOMER_SESSION_SECRET");
        if let Some(secret) = customer_session_secret.as_deref() {
            validate_secret(secret, "FORGE_CUSTOMER_SESSION_SECRET", 32)?;
        }
        let messaging_test_send_allow = parse_messaging_test_send_allow(
            std::env::var("FORGE_MESSAGING_TEST_SEND_ALLOW")
                .ok()
                .as_deref(),
        )?;
        let webauthn_rp_id = optional_env_secret("FORGE_WEBAUTHN_RP_ID")
            .map(|value| validate_webauthn_rp_id(&value))
            .transpose()?;
        let webauthn_origin = match optional_env_secret("FORGE_WEBAUTHN_ORIGIN") {
            Some(raw) => Some(normalize_web_origin(&raw, "FORGE_WEBAUTHN_ORIGIN")?),
            None => public_url
                .as_deref()
                .map(|base| public_url_origin(base, "FORGE_PUBLIC_URL"))
                .transpose()?,
        };
        let tenant_mode = parse_tenant_mode(std::env::var("FORGE_TENANT_MODE").ok().as_deref())?;
        let bootstrap =
            BootstrapAccounts::from_env(&admin_password, !tenant_mode.is_multi())?;
        let migration_mode =
            parse_migration_mode(std::env::var("FORGE_MIGRATION_MODE").ok().as_deref())?;
        let tenant_unscoped_allow = parse_tenant_unscoped_allow(
            std::env::var("FORGE_TENANT_UNSCOPED_ALLOW").ok().as_deref(),
        );
        let mall_single_merchant =
            parse_mall_single_merchant(std::env::var("FORGE_MALL_MODE").ok().as_deref())?;
        let mall_default_merchant = parse_mall_default_merchant(
            std::env::var("FORGE_MALL_DEFAULT_MERCHANT").ok().as_deref(),
        )?;
        let member_cors_origins = std::env::var("FORGE_MEMBER_CORS_ORIGINS")
            .ok()
            .map(|s| {
                s.split(',')
                    .map(|p| p.trim().to_string())
                    .filter(|p| !p.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let member_tenant =
            parse_member_tenant(std::env::var("FORGE_MEMBER_TENANT").ok().as_deref())?;
        let member_tenant_header =
            parse_member_tenant_header(std::env::var("FORGE_MEMBER_TENANT_HEADER").ok().as_deref());
        let member_tenant_allow =
            parse_member_tenant_allow(std::env::var("FORGE_MEMBER_TENANT_ALLOW").ok().as_deref())?;
        let header_required_env = parse_bool_flag(
            std::env::var("FORGE_MEMBER_TENANT_HEADER_REQUIRED")
                .ok()
                .as_deref(),
        );
        let member_tenant_header_required = member_tenant_header.is_some()
            && (header_required_env || matches!(tenant_mode, TenantMode::Multi));

        Ok(Self {
            database_url,
            listen,
            admin_password,
            storage,
            storage_local_root,
            storage_upload_signing_key,
            trust_forwarded,
            otlp_endpoint,
            session_ttl,
            cookie_secure,
            captcha_required,
            redis_url,
            metrics_token,
            expose_docs,
            process_role,
            public_url,
            event_relay_batch,
            job_idle,
            job_concurrency,
            worker_probe_path,
            ws_origins,
            run_seeds,
            seed_samples,
            seed_force,
            smtp,
            mfa_pepper,
            api_key_pepper,
            integrations_pepper,
            verification_pepper,
            messaging_unsubscribe_key,
            customer_session_secret,
            messaging_test_send_allow,
            member_cors_origins,
            member_tenant,
            member_tenant_header,
            member_tenant_header_required,
            member_tenant_allow,
            webauthn_rp_id,
            webauthn_origin,
            tenant_mode,
            bootstrap,
            migration_mode,
            tenant_unscoped_allow,
            mall_single_merchant,
            mall_default_merchant,
        })
    }

    /// Deterministic config for host integration tests.
    ///
    /// Loopback + ephemeral port, docs/captcha off, no Redis/OTLP/metrics secrets.
    /// Does not read or write process environment variables.
    pub fn for_test(database_url: impl Into<String>) -> Self {
        Self {
            database_url: Some(database_url.into()),
            listen: HttpListenConfig::new("127.0.0.1", 0),
            admin_password: TEST_ADMIN_PASSWORD.to_string(),
            storage: StorageConfig {
                absolute_max_upload_bytes: 1024 * 1024,
                absolute_max_image_pixels: 4_000_000,
            },
            storage_local_root: std::env::temp_dir().join("forge-admin-server-test"),
            storage_upload_signing_key: b"forge-test-upload-signing-key-32bytes".to_vec(),
            trust_forwarded: false,
            otlp_endpoint: None,
            session_ttl: Duration::from_secs(60),
            cookie_secure: false,
            captcha_required: false,
            redis_url: None,
            metrics_token: None,
            expose_docs: false,
            process_role: ProcessRole::Api,
            public_url: None,
            event_relay_batch: 100,
            job_idle: Duration::from_millis(1000),
            job_concurrency: 1,
            worker_probe_path: std::path::PathBuf::from(".dev/worker.probe"),
            ws_origins: OriginPolicy::same_origin(),
            run_seeds: true,
            seed_samples: false,
            seed_force: false,
            smtp: None,
            mfa_pepper: None,
            api_key_pepper: None,
            integrations_pepper: None,
            verification_pepper: None,
            messaging_unsubscribe_key: None,
            customer_session_secret: None,
            messaging_test_send_allow: Vec::new(),
            member_cors_origins: Vec::new(),
            member_tenant: "default".into(),
            member_tenant_header: None,
            member_tenant_header_required: false,
            member_tenant_allow: Vec::new(),
            webauthn_rp_id: None,
            webauthn_origin: None,
            tenant_mode: TenantMode::Single,
            bootstrap: BootstrapAccounts::for_test(TEST_ADMIN_PASSWORD),
            migration_mode: MigrationMode::Boot,
            tenant_unscoped_allow: default_tenant_unscoped_allow(),
            mall_single_merchant: true,
            mall_default_merchant: "default".into(),
        }
    }

    /// Request body cap derived from the deployment-owned absolute upload envelope.
    pub fn max_body_bytes(&self) -> usize {
        usize::try_from(self.storage.absolute_max_upload_bytes)
            .unwrap_or(usize::MAX)
            .saturating_add(256 * 1024)
    }
}

/// Resolve the process role with explicit precedence: caller override, then env.
///
/// The caller (CLI `--role`) should pass its value directly; this helper is for
/// the environment fallback and rejects malformed values instead of defaulting.
pub fn resolve_process_role(
    raw: Option<&str>,
    default: ProcessRole,
) -> Result<ProcessRole, String> {
    match raw.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) => ProcessRole::from_str(value).map_err(|error| error.to_string()),
        None => Ok(default),
    }
}

/// Parse `1|0|true|false|on|off|yes|no` booleans used by seed flags.
pub fn parse_env_bool(raw: Option<&str>, default: bool, name: &str) -> Result<bool, String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(default);
    };
    match raw.to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Ok(true),
        "0" | "false" | "off" | "no" => Ok(false),
        other => Err(format!(
            "{name} must be 1|0|true|false|on|off|yes|no, got {other}"
        )),
    }
}

/// Reject obvious example/placeholder secrets before they reach production.
pub fn is_placeholder_secret(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    [
        "change-me",
        "changeme",
        "replace-me",
        "replace-with",
        "your-secret",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
}

/// Validate a deployment secret by minimum byte length and placeholder shape.
pub fn validate_secret(value: &str, name: &str, min_bytes: usize) -> Result<(), String> {
    if value.len() < min_bytes {
        return Err(format!("{name} must be at least {min_bytes} bytes"));
    }
    if is_placeholder_secret(value) {
        return Err(format!("{name} still contains a placeholder value"));
    }
    Ok(())
}

pub(crate) fn resolve_integrations_pepper(
    configured: Option<&str>,
    loopback: bool,
) -> Result<Vec<u8>, String> {
    if let Some(raw) = configured {
        if !loopback {
            validate_secret(raw, "FORGE_INTEGRATIONS_PEPPER", 32)?;
        } else if raw.is_empty() {
            return Err("FORGE_INTEGRATIONS_PEPPER is empty".into());
        }
        return Ok(raw.as_bytes().to_vec());
    }
    if loopback {
        tracing::warn!(
            "FORGE_INTEGRATIONS_PEPPER unset; using ephemeral loopback pepper (dev only)"
        );
        return Ok(b"forge-dev-FORGE_INTEGRATIONS_PEPPER-pepper".to_vec());
    }
    Err("FORGE_INTEGRATIONS_PEPPER is required for non-loopback binds".into())
}

pub(crate) fn resolve_verification_pepper(
    configured: Option<&str>,
    loopback: bool,
) -> Result<Vec<u8>, String> {
    if let Some(raw) = configured {
        if !loopback {
            validate_secret(raw, "FORGE_VERIFICATION_PEPPER", 32)?;
        } else if raw.is_empty() {
            return Err("FORGE_VERIFICATION_PEPPER is empty".into());
        }
        return Ok(raw.as_bytes().to_vec());
    }
    if loopback {
        tracing::warn!(
            "FORGE_VERIFICATION_PEPPER unset; using ephemeral loopback pepper (dev only)"
        );
        return Ok(b"forge-dev-FORGE_VERIFICATION_PEPPER-pepper".to_vec());
    }
    Err("FORGE_VERIFICATION_PEPPER is required for non-loopback binds".into())
}

/// Resolve cookie `Secure` from an explicit override or an HTTPS public URL.
pub fn parse_cookie_secure(raw: Option<&str>, public_url: Option<&str>) -> Result<bool, String> {
    let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(public_url.is_some_and(|url| url.to_ascii_lowercase().starts_with("https://")));
    };
    match raw.to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Ok(true),
        "0" | "false" | "off" | "no" => Ok(false),
        other => Err(format!(
            "FORGE_COOKIE_SECURE must be 1|0|true|false|on|off|yes|no, got {other}"
        )),
    }
}

/// Parse the local upload signing key, requiring it off loopback.
pub fn parse_storage_signing_key(raw: Option<&str>, loopback: bool) -> Result<Vec<u8>, String> {
    if let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) {
        if !loopback {
            validate_secret(raw, "FORGE_STORAGE_UPLOAD_SIGNING_KEY", 32)?;
        }
        return Ok(raw.as_bytes().to_vec());
    }
    if loopback {
        tracing::warn!("FORGE_STORAGE_UPLOAD_SIGNING_KEY unset; using loopback development key");
        return Ok(b"forge-loopback-local-upload-signing-key".to_vec());
    }
    Err("FORGE_STORAGE_UPLOAD_SIGNING_KEY is required for non-loopback binds".into())
}

fn http_origin_parts(raw: &str, name: &str) -> Result<(Uri, String, String), String> {
    let trimmed = raw.trim();
    if trimmed.contains('?') || trimmed.contains('#') {
        return Err(format!(
            "{name} must not include a query string or fragment"
        ));
    }
    let uri: Uri = trimmed
        .parse()
        .map_err(|_| format!("{name} is not a valid absolute URL"))?;
    let scheme = uri
        .scheme_str()
        .ok_or_else(|| format!("{name} must include a scheme"))?
        .to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https") {
        return Err(format!("{name} scheme must be http or https"));
    }
    let authority = uri
        .authority()
        .ok_or_else(|| format!("{name} must include an authority"))?
        .as_str()
        .to_ascii_lowercase();
    if authority.contains('@') {
        return Err(format!("{name} must not contain userinfo"));
    }
    Ok((uri, scheme, authority))
}

/// Normalize an absolute browser origin (scheme + authority only).
pub fn normalize_web_origin(raw: &str, name: &str) -> Result<String, String> {
    let (uri, scheme, authority) = http_origin_parts(raw, name)?;
    if uri.path() != "/" && !uri.path().is_empty() {
        return Err(format!("{name} must not include a path"));
    }
    Ok(format!("{scheme}://{authority}"))
}

/// Derive the browser origin from an already-validated public base URL.
pub fn public_url_origin(base: &str, name: &str) -> Result<String, String> {
    let (_, scheme, authority) = http_origin_parts(base, name)?;
    Ok(format!("{scheme}://{authority}"))
}

/// Validate a WebAuthn relying-party id (hostname only, no scheme/path/port).
pub fn validate_webauthn_rp_id(raw: &str) -> Result<String, String> {
    let value = raw.trim().trim_end_matches('.');
    if value.is_empty()
        || value.contains("://")
        || value.contains('/')
        || value.chars().any(char::is_whitespace)
        || value
            .rsplit_once(':')
            .is_some_and(|(_, port)| port.chars().all(|c| c.is_ascii_digit()))
    {
        return Err(
            "FORGE_WEBAUTHN_RP_ID must be a bare hostname without scheme, path, port, or whitespace"
                .into(),
        );
    }
    Ok(value.to_string())
}

/// Parse `FORGE_WS_ALLOWED_ORIGINS`.
///
/// Empty / unset → same-origin. Comma-separated absolute origins → allow-list.
/// Does not read `X-Forwarded-Host`; only the request `Host` is used for same-origin.
pub fn parse_ws_allowed_origins(raw: Option<&str>) -> Result<OriginPolicy, String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(OriginPolicy::same_origin());
    };
    let origins: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    OriginPolicy::allow(origins).map_err(|e| e.to_string())
}

/// Parse `FORGE_SESSION_TTL_SECS` (default 12 hours; must be a positive integer).
pub fn parse_session_ttl(raw: Option<&str>) -> Result<Duration, String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(Duration::from_secs(60 * 60 * 12));
    };
    let secs: u64 = raw
        .parse()
        .map_err(|_| format!("FORGE_SESSION_TTL_SECS must be a positive integer, got {raw}"))?;
    if secs == 0 {
        return Err("FORGE_SESSION_TTL_SECS must be > 0".into());
    }
    Ok(Duration::from_secs(secs))
}

/// Parse `FORGE_EVENT_RELAY_BATCH` (default 100; must be positive).
pub fn parse_event_relay_batch(raw: Option<&str>) -> Result<usize, String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(100);
    };
    let n: usize = raw
        .parse()
        .map_err(|_| format!("FORGE_EVENT_RELAY_BATCH must be a positive integer, got {raw}"))?;
    if n == 0 {
        return Err("FORGE_EVENT_RELAY_BATCH must be > 0".into());
    }
    Ok(n)
}

/// Parse `FORGE_JOB_IDLE_MS` (default 1000).
pub fn parse_job_idle_ms(raw: Option<&str>) -> Result<Duration, String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(Duration::from_millis(1000));
    };
    let n: u64 = raw
        .parse()
        .map_err(|_| format!("FORGE_JOB_IDLE_MS must be a positive integer, got {raw}"))?;
    if n == 0 {
        return Err("FORGE_JOB_IDLE_MS must be > 0".into());
    }
    Ok(Duration::from_millis(n))
}

/// Parse `FORGE_JOB_CONCURRENCY` (default 1, max 64).
///
/// Each slot is an independent claim loop. Keep the default for handlers that
/// assume serialization; raise it for I/O-bound work.
pub fn parse_job_concurrency(raw: Option<&str>) -> Result<usize, String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(1);
    };
    let n: usize = raw
        .parse()
        .map_err(|_| format!("FORGE_JOB_CONCURRENCY must be a positive integer, got {raw}"))?;
    if n == 0 {
        return Err("FORGE_JOB_CONCURRENCY must be > 0".into());
    }
    if n > 64 {
        return Err("FORGE_JOB_CONCURRENCY must be <= 64".into());
    }
    Ok(n)
}

fn is_loopback_host(host: &str) -> bool {
    forge_kernel::is_loopback_host(host)
}

fn optional_env_secret(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Parse `FORGE_MIGRATION_MODE` (`boot` default, `verify`, `off`).
pub fn parse_migration_mode(raw: Option<&str>) -> Result<MigrationMode, String> {
    match raw.map(str::trim).filter(|value| !value.is_empty()) {
        None => Ok(MigrationMode::Boot),
        Some("boot") => Ok(MigrationMode::Boot),
        Some("verify") => Ok(MigrationMode::Verify),
        Some("off") => Ok(MigrationMode::Off),
        Some(other) => Err(format!(
            "FORGE_MIGRATION_MODE must be boot|verify|off, got `{other}`"
        )),
    }
}

/// Parse `FORGE_TENANT_MODE` (`single` default, or `multi`).
///
/// Retired values (`off|required` and aliases) fail closed — see
/// `docs/UPGRADING.md`.
pub fn parse_tenant_mode(raw: Option<&str>) -> Result<TenantMode, String> {
    let raw = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("single");
    match raw.to_ascii_lowercase().as_str() {
        "single" => Ok(TenantMode::Single),
        "multi" => Ok(TenantMode::Multi),
        other @ ("off" | "required" | "0" | "1" | "false" | "true" | "none" | "on") => {
            Err(format!(
                "FORGE_TENANT_MODE={other} is no longer valid; use single|multi \
             (see docs/UPGRADING.md)"
            ))
        }
        other => Err(format!(
            "FORGE_TENANT_MODE must be single|multi, got {other}"
        )),
    }
}

/// Parse `FORGE_MALL_MODE` (`single` default, or `multi`).
pub fn parse_mall_single_merchant(raw: Option<&str>) -> Result<bool, String> {
    let value = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("single");
    match value.to_ascii_lowercase().as_str() {
        "single" => Ok(true),
        "multi" => Ok(false),
        other => Err(format!("FORGE_MALL_MODE must be single|multi, got {other}")),
    }
}

/// Parse `FORGE_MALL_DEFAULT_MERCHANT` (default `default`).
pub fn parse_mall_default_merchant(raw: Option<&str>) -> Result<String, String> {
    let value = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("default");
    forge_kernel::core::validate_tenant_id(value)
        .map_err(|error| format!("FORGE_MALL_DEFAULT_MERCHANT: {error}"))
}

/// Parse `FORGE_MEMBER_TENANT` (default `default`).
pub fn parse_member_tenant(raw: Option<&str>) -> Result<String, String> {
    let value = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(forge_kernel::core::SINGLE_TENANT_ID);
    forge_kernel::core::validate_tenant_id(value)
        .map_err(|error| format!("FORGE_MEMBER_TENANT: {error}"))
}

/// Parse `FORGE_MEMBER_TENANT_HEADER` (empty → disabled).
pub fn parse_member_tenant_header(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
}

/// Parse comma-separated `FORGE_MEMBER_TENANT_ALLOW`.
pub fn parse_member_tenant_allow(raw: Option<&str>) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for entry in raw.unwrap_or("").split(',').map(str::trim) {
        if entry.is_empty() {
            continue;
        }
        let tenant = forge_kernel::core::validate_tenant_id(entry).map_err(|error| {
            format!("FORGE_MEMBER_TENANT_ALLOW contains invalid tenant: {error}")
        })?;
        if !out.contains(&tenant) {
            out.push(tenant);
        }
    }
    Ok(out)
}

fn parse_bool_flag(raw: Option<&str>) -> bool {
    matches!(
        raw.map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// Built-in unscoped prefixes for core/meta resources (single-tenant surfaces).
pub fn default_tenant_unscoped_allow() -> Vec<String> {
    let mut out = vec![
        "system.".into(),
        "monitor.".into(),
        "storage.".into(),
        "messaging.".into(),
        "task.".into(),
        "integrations.".into(),
    ];
    // AI Admin resources use handler-owned isolation (no tenant_id CRUD field).
    out.extend(
        [
            "ai_connection",
            "ai_model",
            "ai_route",
            "ai_rate_limit_policy",
            "ai_budget_policy",
            "ai_prompt",
            "ai_invocation",
            "ai_usage",
        ]
        .into_iter()
        .map(str::to_string),
    );
    out
}

/// Parse `FORGE_MESSAGING_TEST_SEND_ALLOW` into normalized email destinations.
///
/// Invalid addresses fail configuration loading instead of being silently
/// discarded, which would make the allowlist appear broader than intended.
pub fn parse_messaging_test_send_allow(raw: Option<&str>) -> Result<Vec<String>, String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for part in raw.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let normalized = forge_module_messaging_api::normalize_address(
            forge_module_messaging_api::Channel::Email,
            trimmed,
        )
        .map_err(|error| {
            format!("FORGE_MESSAGING_TEST_SEND_ALLOW contains invalid email {trimmed:?}: {error}")
        })?;
        if !out.iter().any(|e| e == &normalized) {
            out.push(normalized);
        }
    }
    Ok(out)
}

/// Merge builtins with comma-separated `FORGE_TENANT_UNSCOPED_ALLOW` entries
/// (exact resource ids or trailing-dot prefixes).
pub fn parse_tenant_unscoped_allow(raw: Option<&str>) -> Vec<String> {
    let mut out = default_tenant_unscoped_allow();
    if let Some(raw) = raw {
        for part in raw.split(',') {
            let t = part.trim();
            if !t.is_empty() && !out.iter().any(|e| e == t) {
                out.push(t.to_string());
            }
        }
    }
    out
}

/// True when `resource_id` matches an allowlist entry (exact or trailing-`.` prefix).
pub fn tenant_resource_unscoped_allowed(resource_id: &str, allow: &[String]) -> bool {
    allow.iter().any(|entry| {
        if entry.ends_with('.') {
            resource_id.starts_with(entry.as_str())
        } else {
            resource_id == entry.as_str()
        }
    })
}

/// Validate `FORGE_PUBLIC_URL`: require scheme + authority (same rules as `UrlGenerator::with_base`).
pub fn validate_public_url(base: &str) -> Result<(), String> {
    if base.contains('?') || base.contains('#') {
        return Err("FORGE_PUBLIC_URL must not include a query string or fragment".into());
    }
    let uri: Uri = base
        .parse()
        .map_err(|_| "FORGE_PUBLIC_URL is not a valid URL".to_string())?;
    let scheme = uri
        .scheme_str()
        .ok_or_else(|| "FORGE_PUBLIC_URL must include a scheme".to_string())?;
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return Err("FORGE_PUBLIC_URL scheme must be http or https".into());
    }
    let authority = uri
        .authority()
        .ok_or_else(|| "FORGE_PUBLIC_URL must include an authority".to_string())?;
    if authority.as_str().contains('@') {
        return Err("FORGE_PUBLIC_URL must not contain userinfo".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, OnceLock};

    fn env_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    #[test]
    fn obsolete_upload_policy_environment_is_not_read() {
        let _guard = env_lock().lock().expect("env lock");
        // Safety: serialized behind env_lock for this test module.
        unsafe {
            std::env::set_var("FORGE_MAX_UPLOAD_BYTES", "1");
            std::env::set_var("FORGE_UPLOAD_EXTS", "exe");
            std::env::set_var("FORGE_UPLOAD_INTENT_TTL_SECS", "1");
            std::env::set_var("FORGE_STORAGE_QUOTA_BYTES", "1");
            std::env::remove_var("FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES");
            std::env::remove_var("FORGE_STORAGE_ABSOLUTE_MAX_IMAGE_PIXELS");
        }
        let cfg = StorageConfig::from_env().unwrap();
        assert!(cfg.absolute_max_upload_bytes > 1);
        assert_eq!(cfg.absolute_max_upload_bytes, 512 * 1024 * 1024);
        assert_eq!(cfg.absolute_max_image_pixels, 64_000_000);
        unsafe {
            std::env::remove_var("FORGE_MAX_UPLOAD_BYTES");
            std::env::remove_var("FORGE_UPLOAD_EXTS");
            std::env::remove_var("FORGE_UPLOAD_INTENT_TTL_SECS");
            std::env::remove_var("FORGE_STORAGE_QUOTA_BYTES");
        }
    }

    #[test]
    fn invalid_storage_envelopes_fail_closed() {
        let _guard = env_lock().lock().expect("env lock");
        unsafe {
            std::env::set_var("FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES", "not-a-number");
            std::env::remove_var("FORGE_STORAGE_ABSOLUTE_MAX_IMAGE_PIXELS");
        }
        let error = StorageConfig::from_env().unwrap_err();
        assert!(error.contains("FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES"));

        unsafe {
            std::env::set_var("FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES", "0");
        }
        let error = StorageConfig::from_env().unwrap_err();
        assert!(error.contains("must be > 0"));

        unsafe {
            std::env::remove_var("FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES");
        }
    }

    #[test]
    fn max_body_uses_deployment_upload_envelope() {
        let cfg = AppConfig {
            database_url: Some("postgres://x".into()),
            listen: HttpListenConfig::new("127.0.0.1", 1),
            admin_password: "x".into(),
            storage: StorageConfig {
                absolute_max_upload_bytes: 100,
                absolute_max_image_pixels: 100,
            },
            storage_local_root: "/tmp".into(),
            storage_upload_signing_key: b"test-upload-signing-key".to_vec(),
            trust_forwarded: false,
            otlp_endpoint: None,
            session_ttl: Duration::from_secs(1),
            cookie_secure: false,
            captcha_required: true,
            redis_url: None,
            metrics_token: None,
            expose_docs: true,
            process_role: ProcessRole::All,
            public_url: None,
            event_relay_batch: 100,
            job_idle: Duration::from_millis(1000),
            job_concurrency: 1,
            worker_probe_path: std::path::PathBuf::from(".dev/worker.probe"),
            ws_origins: OriginPolicy::same_origin(),
            run_seeds: true,
            seed_samples: false,
            seed_force: false,
            smtp: None,
            mfa_pepper: None,
            api_key_pepper: None,
            integrations_pepper: None,
            verification_pepper: None,
            messaging_unsubscribe_key: None,
            customer_session_secret: None,
            messaging_test_send_allow: Vec::new(),
            member_cors_origins: Vec::new(),
            member_tenant: "default".into(),
            member_tenant_header: None,
            member_tenant_header_required: false,
            member_tenant_allow: Vec::new(),
            webauthn_rp_id: None,
            webauthn_origin: None,
            tenant_mode: TenantMode::Single,
            bootstrap: BootstrapAccounts::for_test("x"),
            migration_mode: MigrationMode::Boot,
            tenant_unscoped_allow: default_tenant_unscoped_allow(),
            mall_single_merchant: true,
            mall_default_merchant: "default".into(),
        };
        assert_eq!(cfg.max_body_bytes(), 100 + 256 * 1024);
    }

    #[test]
    fn ws_origins_default_same_origin() {
        let policy = parse_ws_allowed_origins(None).unwrap();
        assert!(policy
            .check(
                Some(&http::HeaderValue::from_static("https://admin.example.com")),
                Some(&http::HeaderValue::from_static("admin.example.com")),
            )
            .is_ok());
        assert!(policy
            .check(
                Some(&http::HeaderValue::from_static("https://evil.example")),
                Some(&http::HeaderValue::from_static("admin.example.com")),
            )
            .is_err());
    }

    #[test]
    fn ws_origins_allow_list_parses() {
        let policy =
            parse_ws_allowed_origins(Some("https://admin.example.com, https://other.example"))
                .unwrap();
        assert!(policy
            .check(
                Some(&http::HeaderValue::from_static("https://other.example")),
                Some(&http::HeaderValue::from_static("ignored")),
            )
            .is_ok());
    }

    #[test]
    fn ws_origins_malformed_rejected() {
        assert!(parse_ws_allowed_origins(Some("not-a-url")).is_err());
    }

    #[test]
    fn mall_mode_parsers() {
        assert!(parse_mall_single_merchant(None).unwrap());
        assert!(parse_mall_single_merchant(Some(" single ")).unwrap());
        assert!(!parse_mall_single_merchant(Some("MULTI")).unwrap());
        assert!(parse_mall_single_merchant(Some("both")).is_err());
        assert_eq!(parse_mall_default_merchant(None).unwrap(), "default");
        assert!(parse_mall_default_merchant(Some("Bad id")).is_err());
    }

    #[test]
    fn parse_tenant_mode_single_multi_and_rejects_retired_values() {
        assert_eq!(parse_tenant_mode(None).unwrap(), TenantMode::Single);
        assert_eq!(
            parse_tenant_mode(Some("single")).unwrap(),
            TenantMode::Single
        );
        assert_eq!(parse_tenant_mode(Some("MULTI")).unwrap(), TenantMode::Multi);
        for retired in ["off", "required", "0", "1", "true", "false", "on", "none"] {
            let err = parse_tenant_mode(Some(retired)).unwrap_err();
            assert!(err.contains("single|multi"), "{err}");
            assert!(err.contains("UPGRADING"), "{err}");
        }
        let err = parse_tenant_mode(Some("weird")).unwrap_err();
        assert!(err.contains("single|multi"), "{err}");
    }

    #[test]
    fn member_tenant_parsers() {
        assert_eq!(parse_member_tenant(None).unwrap(), "default");
        assert_eq!(parse_member_tenant(Some("  acme  ")).unwrap(), "acme");
        assert!(parse_member_tenant(Some("Acme/Prod")).is_err());
        assert_eq!(
            parse_member_tenant_header(Some("X-Forge-Tenant")),
            Some("x-forge-tenant".into())
        );
        assert_eq!(parse_member_tenant_header(Some("")), None);
        assert_eq!(
            parse_member_tenant_allow(Some("a, b ,c, a")).unwrap(),
            vec!["a".to_string(), "b".into(), "c".into()]
        );
        assert!(parse_member_tenant_allow(Some("ok, Bad")).is_err());
        assert!(parse_bool_flag(Some("1")));
        assert!(!parse_bool_flag(Some("0")));
    }

    #[test]
    fn unscoped_allow_matches_dot_prefix_and_exact_ai_ids() {
        let allow = default_tenant_unscoped_allow();
        assert!(tenant_resource_unscoped_allowed("system.users", &allow));
        assert!(tenant_resource_unscoped_allowed("ai_connection", &allow));
        assert!(tenant_resource_unscoped_allowed("ai_budget_policy", &allow));
        assert!(!tenant_resource_unscoped_allowed("ai_unknown", &allow));
        assert!(!tenant_resource_unscoped_allowed("orders", &allow));
        assert!(!tenant_resource_unscoped_allowed("mall.order", &allow));
    }

    #[test]
    fn event_relay_batch_rejects_zero() {
        let err = parse_event_relay_batch(Some("0")).unwrap_err();
        assert!(err.contains("> 0"), "{err}");
    }

    #[test]
    fn event_relay_batch_default_and_positive() {
        assert_eq!(parse_event_relay_batch(None).unwrap(), 100);
        assert_eq!(parse_event_relay_batch(Some("25")).unwrap(), 25);
    }

    #[test]
    fn job_concurrency_defaults_and_validates_bounds() {
        assert_eq!(parse_job_concurrency(None).unwrap(), 1);
        assert_eq!(parse_job_concurrency(Some("8")).unwrap(), 8);
        assert!(parse_job_concurrency(Some("0")).is_err());
        assert!(parse_job_concurrency(Some("65")).is_err());
        assert!(parse_job_concurrency(Some("nope")).is_err());
    }

    #[test]
    fn loopback_detection() {
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("[::1]"));
        assert!(!is_loopback_host("0.0.0.0"));
    }

    #[test]
    fn missing_public_url_leaves_relatives_usable() {
        use forge_web_axum::{RouteCatalog, UrlGenerator};
        use http::Method;

        let cfg = AppConfig::for_test("postgres://x");
        assert!(cfg.public_url.is_none());
        let catalog = RouteCatalog::new().named("host.health", Method::GET, "/health");
        let gen = UrlGenerator::try_from_catalog(&catalog).unwrap();
        assert_eq!(gen.relative("host.health", &[]).unwrap(), "/health");
    }

    #[test]
    fn valid_public_url_yields_absolute() {
        use forge_web_axum::{RouteCatalog, UrlGenerator};
        use http::Method;

        let catalog = RouteCatalog::new().named("host.ready", Method::GET, "/ready");
        let gen = UrlGenerator::try_from_catalog(&catalog)
            .unwrap()
            .with_base("https://example.com/app/")
            .unwrap();
        assert_eq!(
            gen.absolute("host.ready", &[]).unwrap(),
            "https://example.com/app/ready"
        );
        assert!(validate_public_url("https://example.com/app/").is_ok());
    }

    #[test]
    fn invalid_public_url_rejected() {
        assert!(validate_public_url("not a url").is_err());
        assert!(validate_public_url("/relative").is_err());
        assert!(validate_public_url("https://example.com").is_ok());
        assert!(validate_public_url("ftp://example.com").is_err());
        assert!(validate_public_url("https://user@example.com").is_err());
        assert!(validate_public_url("https://example.com/?q=1").is_err());
        assert!(validate_public_url("https://example.com/#fragment").is_err());
    }

    #[test]
    fn storage_local_root_is_deployment_owned() {
        let cfg = AppConfig::for_test("postgres://x");
        assert_eq!(
            cfg.storage_local_root,
            std::env::temp_dir().join("forge-admin-server-test")
        );
        assert!(cfg.storage_upload_signing_key.len() >= 32);
    }

    #[test]
    fn non_loopback_requires_upload_signing_key() {
        let err = parse_storage_signing_key(None, false).unwrap_err();
        assert!(err.contains("FORGE_STORAGE_UPLOAD_SIGNING_KEY"), "{err}");
        assert!(parse_storage_signing_key(None, true).is_ok());
    }

    #[test]
    fn upload_signing_key_rejects_short_secret() {
        let err = parse_storage_signing_key(Some("short"), false).unwrap_err();
        assert!(err.contains("32 bytes"), "{err}");
    }

    #[test]
    fn seed_flags_default_run_enabled_force_off() {
        assert!(parse_env_bool(None, true, "FORGE_RUN_SEEDS").unwrap());
        assert!(!parse_env_bool(None, false, "FORGE_SEED_FORCE").unwrap());
        assert!(!parse_env_bool(None, false, "FORGE_SEED_SAMPLES").unwrap());
        let cfg = AppConfig::for_test("postgres://x");
        assert!(cfg.run_seeds);
        assert!(!cfg.seed_samples);
        assert!(!cfg.seed_force);
    }

    #[test]
    fn seed_flags_parse_explicit_values() {
        assert!(!parse_env_bool(Some("0"), true, "FORGE_RUN_SEEDS").unwrap());
        assert!(parse_env_bool(Some("true"), false, "FORGE_SEED_FORCE").unwrap());
        let err = parse_env_bool(Some("maybe"), true, "FORGE_RUN_SEEDS").unwrap_err();
        assert!(err.contains("FORGE_RUN_SEEDS"), "{err}");
    }

    #[test]
    fn seed_force_without_run_remains_valid_but_inert() {
        // Force is allowed even when seeding is disabled; callers must no-op.
        assert!(parse_env_bool(Some("1"), false, "FORGE_SEED_FORCE").unwrap());
        assert!(!parse_env_bool(Some("off"), true, "FORGE_RUN_SEEDS").unwrap());
    }
}

#[cfg(test)]
mod deployment_validation_tests {
    use super::*;

    #[test]
    fn placeholders_and_short_secrets_fail_closed() {
        assert!(validate_secret("change-me-please1", "SECRET", 8).is_err());
        assert!(validate_secret("short1", "SECRET", 32).is_err());
        assert!(validate_secret("0123456789abcdef0123456789abcdef", "SECRET", 32).is_ok());
    }

    #[test]
    fn cookie_secure_precedence_and_https_auto() {
        assert!(!parse_cookie_secure(None, None).unwrap());
        assert!(parse_cookie_secure(None, Some("https://admin.example.com")).unwrap());
        assert!(!parse_cookie_secure(Some("0"), Some("https://admin.example.com")).unwrap());
        assert!(parse_cookie_secure(Some("1"), None).unwrap());
        assert!(parse_cookie_secure(Some("maybe"), None).is_err());
    }

    #[test]
    fn web_origin_and_rp_id_are_validated_and_normalized() {
        assert_eq!(
            normalize_web_origin("HTTPS://Admin.Example.com/", "ORIGIN").unwrap(),
            "https://admin.example.com"
        );
        assert_eq!(
            public_url_origin("https://admin.example.com/forge", "PUBLIC").unwrap(),
            "https://admin.example.com"
        );
        assert!(normalize_web_origin("https://admin.example.com/app", "ORIGIN").is_err());
        assert!(normalize_web_origin("https://user@admin.example.com", "ORIGIN").is_err());
        assert_eq!(
            validate_webauthn_rp_id("admin.example.com.").unwrap(),
            "admin.example.com"
        );
        assert!(validate_webauthn_rp_id("https://admin.example.com").is_err());
        assert!(validate_webauthn_rp_id("admin.example.com:443").is_err());
    }

    #[test]
    fn session_ttl_rejects_malformed_or_zero_values() {
        assert_eq!(
            parse_session_ttl(None).unwrap(),
            Duration::from_secs(60 * 60 * 12)
        );
        assert_eq!(
            parse_session_ttl(Some("60")).unwrap(),
            Duration::from_secs(60)
        );
        assert!(parse_session_ttl(Some("nope")).is_err());
        assert!(parse_session_ttl(Some("0")).is_err());
    }

    #[test]
    fn test_send_allowlist_rejects_invalid_addresses() {
        assert_eq!(
            parse_messaging_test_send_allow(None).unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(
            parse_messaging_test_send_allow(Some(" QA@Example.com,qa@example.com ")).unwrap(),
            vec!["qa@example.com".to_string()]
        );
        assert!(parse_messaging_test_send_allow(Some("not-an-email")).is_err());
    }

    #[test]
    fn process_role_precedence_and_invalid_values() {
        assert_eq!(
            resolve_process_role(None, ProcessRole::All).unwrap(),
            ProcessRole::All
        );
        assert_eq!(
            resolve_process_role(Some("worker"), ProcessRole::All).unwrap(),
            ProcessRole::Worker
        );
        assert!(resolve_process_role(Some("not-a-role"), ProcessRole::All).is_err());
    }
}
