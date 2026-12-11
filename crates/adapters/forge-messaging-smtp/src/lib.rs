//! SMTP [`EmailTransport`] adapter (lettre).
//!
//! Enable from the host when `FORGE_SMTP_HOST` (+ `FORGE_SMTP_FROM`) are set.
//! Without those vars the host keeps the in-module log transport.

use forge_module_messaging_api::{
    DeliveryReceipt, EmailMessage, EmailTransport, SendError, SendErrorClass, SendFuture,
    SenderInfo, VerificationChannel, VerificationDelivery, VerificationDeliveryError,
    VerificationDeliveryReceipt, VerificationFuture, VerificationRequest,
};
use lettre::message::{header::ContentType, Mailbox, Message};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use std::sync::Arc;
use std::time::Duration;

/// TLS mode for outbound SMTP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtpTls {
    /// STARTTLS on the submission port (typical 587).
    StartTls,
    /// Implicit TLS (typical 465).
    Wrapper,
}

impl SmtpTls {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "starttls" | "start_tls" | "start-tls" => Ok(Self::StartTls),
            "wrapper" | "tls" | "ssl" | "implicit" => Ok(Self::Wrapper),
            other => Err(format!("SMTP TLS must be starttls|wrapper, got {other}")),
        }
    }
}

/// Host-facing SMTP settings (no secrets logged).
#[derive(Clone)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub from: String,
    pub tls: SmtpTls,
    pub reply_to: Option<Mailbox>,
    pub connection_timeout: Duration,
    pub timeout: Duration,
}

impl std::fmt::Debug for SmtpConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SmtpConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[redacted]"))
            .field("from", &self.from)
            .field("tls", &self.tls)
            .field("reply_to", &self.reply_to)
            .field("connection_timeout", &self.connection_timeout)
            .field("timeout", &self.timeout)
            .finish()
    }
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
            reply_to: None,
            connection_timeout: Duration::from_secs(10),
            timeout: Duration::from_secs(20),
        }))
    }
}

/// Async SMTP transport implementing messaging-api `EmailTransport`.
pub struct SmtpEmailTransport {
    mailer: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
    reply_to: Option<Mailbox>,
    timeout: Duration,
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
        };
        if let (Some(user), Some(pass)) = (cfg.username.as_ref(), cfg.password.as_ref()) {
            builder = builder.credentials(Credentials::new(user.clone(), pass.clone()));
        }
        builder = builder.timeout(Some(cfg.connection_timeout));
        Ok(Self {
            mailer: builder.build(),
            from,
            reply_to: cfg.reply_to.clone(),
            timeout: cfg.timeout,
        })
    }

    pub fn shared(cfg: &SmtpConfig) -> Result<Arc<Self>, String> {
        Ok(Arc::new(Self::try_new(cfg)?))
    }

    fn build_verification_message(&self, request: &VerificationRequest) -> Result<Message, String> {
        if request.channel != VerificationChannel::Email {
            return Err("smtp received a non-email channel".into());
        }
        let to: Mailbox = request
            .destination
            .parse()
            .map_err(|error| format!("verification email destination: {error}"))?;
        let mut builder = Message::builder()
            .from(self.from.clone())
            .to(to)
            .subject("Forge verification code")
            .date_now()
            .message_id(None);
        if let Some(reply_to) = self.reply_to.clone() {
            builder = builder.reply_to(reply_to);
        }
        builder
            .header(ContentType::TEXT_PLAIN)
            .body(format!(
                "Your Forge verification code is {}. It expires in {} seconds.",
                request.code, request.expires_in_secs
            ))
            .map_err(|error| format!("build verification email: {error}"))
    }
}

impl EmailTransport for SmtpEmailTransport {
    fn sender(&self) -> SenderInfo {
        SenderInfo::configured("smtp")
    }

    fn send<'a>(&'a self, message: &'a EmailMessage) -> SendFuture<'a, DeliveryReceipt> {
        Box::pin(async move {
            let to_mb: Mailbox = message
                .to
                .parse()
                .map_err(|e| {
                    SendError::new(SendErrorClass::Permanent, format!("email to address: {e}"))
                })?;
            let email = Message::builder()
                .from(self.from.clone())
                .to(to_mb)
                .subject(message.subject.clone())
                .header(ContentType::TEXT_PLAIN)
                .body(message.text.clone())
                .map_err(|e| {
                    SendError::new(SendErrorClass::Permanent, format!("build email: {e}"))
                })?;
            tokio::time::timeout(self.timeout, self.mailer.send(email))
                .await
                .map_err(|_| {
                    SendError::new(SendErrorClass::UnknownOutcome, "smtp send timed out")
                })?
                .map_err(|e| {
                    SendError::new(SendErrorClass::UnknownOutcome, format!("smtp send: {e}"))
                })?;
            tracing::info!(channel = "email", to = "***", driver = "smtp", "messaging deliver");
            Ok(DeliveryReceipt::accepted(None))
        })
    }
}

impl VerificationDelivery for SmtpEmailTransport {
    fn channel(&self) -> VerificationChannel {
        VerificationChannel::Email
    }

    fn send<'a>(
        &'a self,
        request: &'a VerificationRequest,
    ) -> VerificationFuture<'a, VerificationDeliveryReceipt> {
        Box::pin(async move {
            let email = self.build_verification_message(request).map_err(|error| {
                if error.contains("destination") {
                    VerificationDeliveryError::InvalidDestination(error)
                } else {
                    VerificationDeliveryError::InvalidConfiguration(error)
                }
            })?;
            tokio::time::timeout(self.timeout, self.mailer.send(email))
                .await
                .map_err(|_| {
                    VerificationDeliveryError::OutcomeUnknown(
                        "smtp verification send timed out".into(),
                    )
                })?
                .map_err(|error| {
                    VerificationDeliveryError::OutcomeUnknown(format!(
                        "smtp verification send: {error}"
                    ))
                })?;
            Ok(VerificationDeliveryReceipt {
                mode: forge_module_messaging_api::VerificationDeliveryMode::Live,
                provider_request_id: None,
            })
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
        assert!(SmtpTls::parse("bogus").is_err());
    }

    #[test]
    fn verification_message_has_required_headers_and_private_code() {
        let config = SmtpConfig {
            host: "smtp.example.com".into(),
            port: 587,
            username: None,
            password: None,
            from: "noreply@example.com".into(),
            tls: SmtpTls::StartTls,
            reply_to: Some("support@example.com".parse().unwrap()),
            connection_timeout: Duration::from_secs(10),
            timeout: Duration::from_secs(20),
        };
        let transport = SmtpEmailTransport::try_new(&config).unwrap();
        let request = forge_module_messaging_api::VerificationRequest {
            channel: forge_module_messaging_api::VerificationChannel::Email,
            challenge_key: "challenge-1".into(),
            destination: "member@example.com".into(),
            code: "123456".into(),
            expires_in_secs: 300,
            locale: forge_module_messaging_api::MessageLocale::default(),
        };
        let message = transport.build_verification_message(&request).unwrap();
        let rendered = String::from_utf8(message.formatted()).unwrap();
        assert!(rendered.contains("To: member@example.com"));
        assert!(rendered.contains("From: noreply@example.com"));
        assert!(rendered.contains("Reply-To: support@example.com"));
        assert!(rendered.contains("Subject: Forge verification code"));
        assert!(rendered.contains("Message-ID: <"));
        assert!(rendered.contains("Date: "));
        assert!(rendered.contains("123456"));
    }
}
