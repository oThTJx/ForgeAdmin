//! SMTP [`EmailTransport`] adapter (lettre).
//!
//! Enable from the host when `FORGE_SMTP_HOST` (+ `FORGE_SMTP_FROM`) are set.
//! Without those vars the host keeps the in-module log transport.

use forge_module_messaging_api::{
    Channel, DeliveryReceipt, EmailMessage, EmailTransport, MessageLocale, SendError,
    SendErrorClass, SendFuture, SenderInfo, TemplateCatalog, VerificationChannel,
    VerificationDelivery, VerificationDeliveryError, VerificationDeliveryReceipt,
    VerificationFuture, VerificationRequest,
};
use lettre::message::header::{HeaderName, HeaderValue};
use lettre::message::{Mailbox, Message, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use std::collections::BTreeMap;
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
    /// Display name for the From header (vault/`FORGE_SMTP_FROM_NAME`).
    pub from_name: Option<String>,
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
            .field("from_name", &self.from_name)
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
        let from_name = std::env::var("FORGE_SMTP_FROM_NAME")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Ok(Some(Self {
            host,
            port,
            username,
            password,
            from,
            from_name,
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
    from_domain: String,
    timeout: Duration,
    templates: Arc<dyn TemplateCatalog>,
}

impl SmtpEmailTransport {
    pub fn try_new(cfg: &SmtpConfig, templates: Arc<dyn TemplateCatalog>) -> Result<Self, String> {
        let parsed: Mailbox = cfg
            .from
            .parse()
            .map_err(|e| format!("FORGE_SMTP_FROM parse: {e}"))?;
        if let Some(name) = &cfg.from_name {
            if name.chars().any(|c| c == '\r' || c == '\n') {
                return Err("FORGE_SMTP_FROM_NAME contains CR/LF".into());
            }
        }
        let from = Mailbox::new(cfg.from_name.clone(), parsed.email.clone());
        let from_domain = parsed.email.domain().to_string();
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
        // lettre builder slot = SMTP I/O / connection timeout
        builder = builder.timeout(Some(cfg.connection_timeout));
        Ok(Self {
            mailer: builder.build(),
            from,
            reply_to: cfg.reply_to.clone(),
            from_domain,
            timeout: cfg.timeout,
            templates,
        })
    }

    pub fn shared(
        cfg: &SmtpConfig,
        templates: Arc<dyn TemplateCatalog>,
    ) -> Result<Arc<Self>, String> {
        Ok(Arc::new(Self::try_new(cfg, templates)?))
    }

    /// Build a lettre [`Message`] from the typed outbound contract (no network I/O).
    pub fn build_message(&self, message: &EmailMessage) -> Result<Message, SendError> {
        reject_crlf("to", &message.to)?;
        reject_crlf("subject", &message.subject)?;
        if let Some(reply_to) = &message.reply_to {
            reject_crlf("reply_to", reply_to)?;
        }
        if let Some(list) = &message.list_unsubscribe {
            reject_crlf("list_unsubscribe.url", &list.url)?;
        }
        if let Some(message_id) = &message.message_id {
            reject_crlf("message_id", message_id)?;
        }

        let to_mb: Mailbox = message.to.parse().map_err(|e| {
            SendError::new(SendErrorClass::Permanent, format!("email to address: {e}"))
        })?;

        let message_id = match &message.message_id {
            Some(id) if id.starts_with('<') && id.ends_with('>') => id.clone(),
            Some(id) => format!("<{id}>"),
            None => format!("<{}@{}>", uuid::Uuid::new_v4(), self.from_domain),
        };

        let mut builder = Message::builder()
            .from(self.from.clone())
            .to(to_mb)
            .subject(message.subject.clone())
            .date_now()
            .message_id(Some(message_id));

        let reply_to = message
            .reply_to
            .as_deref()
            .map(|raw| {
                raw.parse::<Mailbox>().map_err(|e| {
                    SendError::new(SendErrorClass::Permanent, format!("reply_to: {e}"))
                })
            })
            .transpose()?
            .or_else(|| self.reply_to.clone());
        if let Some(reply_to) = reply_to {
            builder = builder.reply_to(reply_to);
        }

        let mut email = if let Some(html) = &message.html {
            builder.multipart(MultiPart::alternative_plain_html(
                message.text.clone(),
                html.clone(),
            ))
        } else {
            builder.singlepart(SinglePart::plain(message.text.clone()))
        }
        .map_err(|e| SendError::new(SendErrorClass::Permanent, format!("build email: {e}")))?;

        if let Some(list) = &message.list_unsubscribe {
            email.headers_mut().insert_raw(HeaderValue::new(
                HeaderName::new_from_ascii_str("List-Unsubscribe"),
                format!("<{}>", list.url),
            ));
            if list.one_click {
                email.headers_mut().insert_raw(HeaderValue::new(
                    HeaderName::new_from_ascii_str("List-Unsubscribe-Post"),
                    "List-Unsubscribe=One-Click".into(),
                ));
            }
        }
        if message.auto_submitted {
            email.headers_mut().insert_raw(HeaderValue::new(
                HeaderName::new_from_ascii_str("Auto-Submitted"),
                "auto-generated".into(),
            ));
        }
        Ok(email)
    }

    /// Render `verification.code` via the bound [`TemplateCatalog`] (no network I/O).
    pub async fn build_verification_message(
        &self,
        request: &VerificationRequest,
    ) -> Result<Message, String> {
        if request.channel != VerificationChannel::Email {
            return Err("smtp received a non-email channel".into());
        }
        let ttl_minutes = request.expires_in_secs.div_ceil(60).max(1).to_string();
        let mut vars = BTreeMap::new();
        vars.insert("code".into(), request.code.clone());
        vars.insert("ttl_minutes".into(), ttl_minutes);
        let locale = if matches!(request.locale, MessageLocale::En | MessageLocale::Zh) {
            request.locale
        } else {
            MessageLocale::Zh
        };
        let rendered = self
            .templates
            .render(
                "verification.code",
                Channel::Email,
                locale,
                &request.tenant_id,
                &vars,
            )
            .await
            .map_err(|e| e.to_string())?;
        let message = EmailMessage {
            to: request.destination.clone(),
            subject: rendered
                .subject
                .unwrap_or_else(|| "Forge verification code".into()),
            text: rendered.text,
            html: rendered.html,
            reply_to: None,
            list_unsubscribe: None,
            auto_submitted: true,
            message_id: None,
        };
        self.build_message(&message).map_err(|error| error.message)
    }
}

impl EmailTransport for SmtpEmailTransport {
    fn sender(&self) -> SenderInfo {
        SenderInfo::configured("smtp")
    }

    fn send<'a>(&'a self, message: &'a EmailMessage) -> SendFuture<'a, DeliveryReceipt> {
        Box::pin(async move {
            let email = self.build_message(message)?;
            let provider_message_id = email.headers().get_raw("Message-ID").map(str::to_string);
            // overall request timeout (separate from lettre connection/I/O timeout)
            tokio::time::timeout(self.timeout, self.mailer.send(email))
                .await
                .map_err(|_| SendError::new(SendErrorClass::UnknownOutcome, "smtp send timed out"))?
                .map_err(classify_smtp_error)?;
            tracing::info!(
                channel = "email",
                provider = "smtp",
                to = %mask_email(&message.to),
                provider_id = provider_message_id.as_deref().unwrap_or(""),
                "messaging deliver"
            );
            Ok(DeliveryReceipt::accepted(provider_message_id))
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
            let email = self
                .build_verification_message(request)
                .await
                .map_err(|error| {
                    if error.contains("destination") || error.contains("to address") {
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
                    let classified = classify_smtp_error(error);
                    match classified.class {
                        SendErrorClass::Permanent => VerificationDeliveryError::ProviderRejected {
                            code: classified.code.unwrap_or_else(|| "smtp_permanent".into()),
                            request_id: None,
                        },
                        SendErrorClass::Transient | SendErrorClass::RateLimited => {
                            VerificationDeliveryError::ProviderUnavailable(classified.message)
                        }
                        _ => VerificationDeliveryError::OutcomeUnknown(classified.message),
                    }
                })?;
            Ok(VerificationDeliveryReceipt {
                mode: forge_module_messaging_api::VerificationDeliveryMode::Live,
                provider_request_id: None,
            })
        })
    }
}

fn reject_crlf(label: &str, value: &str) -> Result<(), SendError> {
    if value.chars().any(|c| c == '\r' || c == '\n') {
        Err(SendError::new(
            SendErrorClass::Permanent,
            format!("{label} contains CR/LF"),
        ))
    } else {
        Ok(())
    }
}

fn classify_smtp_error(error: lettre::transport::smtp::Error) -> SendError {
    if error.is_permanent() {
        SendError::new(SendErrorClass::Permanent, format!("smtp send: {error}"))
    } else if error.is_transient() {
        SendError::new(SendErrorClass::Transient, format!("smtp send: {error}"))
    } else {
        SendError::new(
            SendErrorClass::UnknownOutcome,
            format!("smtp send: {error}"),
        )
    }
}

fn mask_email(address: &str) -> String {
    match address.split_once('@') {
        Some((user, domain)) => {
            format!("{}***@{}", user.chars().next().unwrap_or('*'), domain)
        }
        None => "***".into(),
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

    #[tokio::test]
    async fn verification_message_has_required_headers_and_private_code() {
        let config = SmtpConfig {
            host: "smtp.example.com".into(),
            port: 587,
            username: None,
            password: None,
            from: "noreply@example.com".into(),
            from_name: None,
            tls: SmtpTls::StartTls,
            reply_to: Some("support@example.com".parse().unwrap()),
            connection_timeout: Duration::from_secs(10),
            timeout: Duration::from_secs(20),
        };
        let templates = Arc::new(forge_module_messaging::TemplateService::seeded_memory());
        let transport = SmtpEmailTransport::try_new(&config, templates).unwrap();
        let request = forge_module_messaging_api::VerificationRequest {
            channel: forge_module_messaging_api::VerificationChannel::Email,
            tenant_id: "default".into(),
            challenge_key: "challenge-1".into(),
            destination: "member@example.com".into(),
            code: "123456".into(),
            expires_in_secs: 300,
            locale: forge_module_messaging_api::MessageLocale::En,
        };
        let message = transport
            .build_verification_message(&request)
            .await
            .unwrap();
        let rendered = String::from_utf8(message.formatted()).unwrap();
        assert!(rendered.contains("To: member@example.com"));
        assert!(rendered.contains("From: noreply@example.com"));
        assert!(rendered.contains("Reply-To: support@example.com"));
        assert!(rendered.contains("Your Forge verification code"));
        assert!(rendered.contains("text/html"));
        assert!(rendered.contains("Message-ID: <"));
        assert!(rendered.contains("Date: "));
        assert!(rendered.contains("123456"));
        assert!(rendered.contains("Auto-Submitted: auto-generated"));
    }
}
