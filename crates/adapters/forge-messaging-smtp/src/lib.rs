//! SMTP [`EmailTransport`] adapter (lettre).
//!
//! Enable from the host when `FORGE_SMTP_HOST` (+ `FORGE_SMTP_FROM`) are set.
//! Without those vars the host keeps the in-module log transport.

use forge_module_messaging_api::{ApiError, EmailTransport, MsgFuture};
use lettre::message::{header::ContentType, Mailbox, Message};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use std::sync::Arc;

/// TLS mode for outbound SMTP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtpTls {
    /// STARTTLS on the submission port (typical 587).
    StartTls,
    /// Implicit TLS (typical 465).
    Wrapper,
    /// Plain SMTP (local/dev only).
    None,
}

impl SmtpTls {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "starttls" | "start_tls" | "start-tls" => Ok(Self::StartTls),
            "wrapper" | "tls" | "ssl" | "implicit" => Ok(Self::Wrapper),
            "none" | "off" | "plain" => Ok(Self::None),
            other => Err(format!(
                "FORGE_SMTP_TLS must be starttls|wrapper|none, got {other}"
            )),
        }
    }
}

/// Host-facing SMTP settings (no secrets logged).
#[derive(Debug, Clone)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub from: String,
    pub tls: SmtpTls,
}

impl SmtpConfig {
    /// Load from `FORGE_SMTP_*`. Returns `Ok(None)` when `FORGE_SMTP_HOST` is unset/empty.
    pub fn from_env() -> Result<Option<Self>, String> {
        let host = match std::env::var("FORGE_SMTP_HOST") {
            Ok(v) => {
                let t = v.trim().to_string();
                if t.is_empty() {
                    return Ok(None);
                }
                t
            }
            Err(_) => return Ok(None),
        };
        let from = std::env::var("FORGE_SMTP_FROM")
            .map_err(|_| "FORGE_SMTP_FROM is required when FORGE_SMTP_HOST is set".to_string())?
            .trim()
            .to_string();
        if from.is_empty() {
            return Err("FORGE_SMTP_FROM is empty".into());
        }
        let port = match std::env::var("FORGE_SMTP_PORT") {
            Ok(raw) => raw
                .trim()
                .parse::<u16>()
                .map_err(|_| format!("FORGE_SMTP_PORT invalid: {raw}"))?,
            Err(_) => match SmtpTls::parse(
                &std::env::var("FORGE_SMTP_TLS").unwrap_or_else(|_| "starttls".into()),
            )? {
                SmtpTls::Wrapper => 465,
                _ => 587,
            },
        };
        let tls = match std::env::var("FORGE_SMTP_TLS") {
            Ok(raw) if !raw.trim().is_empty() => SmtpTls::parse(&raw)?,
            _ => SmtpTls::StartTls,
        };
        let username = std::env::var("FORGE_SMTP_USER")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let password = std::env::var("FORGE_SMTP_PASSWORD")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if username.is_some() != password.is_some() {
            return Err(
                "FORGE_SMTP_USER and FORGE_SMTP_PASSWORD must both be set or both omitted".into(),
            );
        }
        Ok(Some(Self {
            host,
            port,
            username,
            password,
            from,
            tls,
        }))
    }
}

/// Async SMTP transport implementing messaging-api `EmailTransport`.
pub struct SmtpEmailTransport {
    mailer: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
}

impl SmtpEmailTransport {
    pub fn try_new(cfg: &SmtpConfig) -> Result<Self, String> {
        let from: Mailbox = cfg
            .from
            .parse()
            .map_err(|e| format!("FORGE_SMTP_FROM parse: {e}"))?;
        let mut builder = match cfg.tls {
            SmtpTls::StartTls => {
                let tls = TlsParameters::new(cfg.host.clone())
                    .map_err(|e| format!("smtp tls params: {e}"))?;
                AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&cfg.host)
                    .map_err(|e| format!("smtp starttls relay: {e}"))?
                    .port(cfg.port)
                    .tls(Tls::Required(tls))
            }
            SmtpTls::Wrapper => {
                let tls = TlsParameters::new(cfg.host.clone())
                    .map_err(|e| format!("smtp tls params: {e}"))?;
                AsyncSmtpTransport::<Tokio1Executor>::relay(&cfg.host)
                    .map_err(|e| format!("smtp tls relay: {e}"))?
                    .port(cfg.port)
                    .tls(Tls::Wrapper(tls))
            }
            SmtpTls::None => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&cfg.host)
                .port(cfg.port),
        };
        if let (Some(user), Some(pass)) = (cfg.username.as_ref(), cfg.password.as_ref()) {
            builder = builder.credentials(Credentials::new(user.clone(), pass.clone()));
        }
        Ok(Self {
            mailer: builder.build(),
            from,
        })
    }

    pub fn shared(cfg: &SmtpConfig) -> Result<Arc<Self>, String> {
        Ok(Arc::new(Self::try_new(cfg)?))
    }
}

impl EmailTransport for SmtpEmailTransport {
    fn send<'a>(
        &'a self,
        to: &'a str,
        subject: &'a str,
        body: &'a str,
    ) -> MsgFuture<'a, ()> {
        Box::pin(async move {
            let to_mb: Mailbox = to
                .parse()
                .map_err(|e| ApiError::Invalid(format!("email to address: {e}")))?;
            let email = Message::builder()
                .from(self.from.clone())
                .to(to_mb)
                .subject(subject)
                .header(ContentType::TEXT_PLAIN)
                .body(body.to_string())
                .map_err(|e| ApiError::Internal(format!("build email: {e}")))?;
            self.mailer
                .send(email)
                .await
                .map_err(|e| ApiError::Internal(format!("smtp send: {e}")))?;
            tracing::info!(channel = "email", %to, %subject, driver = "smtp", "messaging deliver");
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tls_parse_accepts_aliases() {
        assert_eq!(SmtpTls::parse("starttls").unwrap(), SmtpTls::StartTls);
        assert_eq!(SmtpTls::parse("wrapper").unwrap(), SmtpTls::Wrapper);
        assert_eq!(SmtpTls::parse("none").unwrap(), SmtpTls::None);
        assert!(SmtpTls::parse("bogus").is_err());
    }
}
