//! Messaging contract surface. Other modules may depend on this crate only.

use forge_kernel::core::{IdempotencyKey, ModuleContext};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;
use thiserror::Error;

pub const MODULE_ID: &str = "forge.module.messaging";

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ApiError {
    #[error("forbidden")]
    Forbidden,
    #[error("not found")]
    NotFound,
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("internal: {0}")]
    Internal(String),
}

pub type MsgFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, ApiError>> + Send + 'a>>;

pub type VerificationFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, VerificationDeliveryError>> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    InApp,
    Email,
    Sms,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageCategory {
    System,
    Security,
    Ops,
    Biz,
    Announce,
}

impl MessageCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Security => "security",
            Self::Ops => "ops",
            Self::Biz => "biz",
            Self::Announce => "announce",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "security" => Self::Security,
            "ops" => Self::Ops,
            "biz" => Self::Biz,
            "announce" => Self::Announce,
            _ => Self::System,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    All,
    Users { ids: Vec<String> },
    Roles { ids: Vec<String> },
    Depts { ids: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifyRequest {
    pub user_id: String,
    pub title: String,
    pub body: String,
    #[serde(default = "default_level")]
    pub level: String,
    pub link: Option<String>,
    #[serde(default)]
    pub category: Option<MessageCategory>,
    #[serde(default)]
    pub source_module: Option<String>,
    #[serde(default)]
    pub channels: Vec<Channel>,
}

fn default_level() -> String {
    "info".into()
}

impl NotifyRequest {
    pub fn in_app(
        user_id: impl Into<String>,
        title: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        Self {
            user_id: user_id.into(),
            title: title.into(),
            body: body.into(),
            level: "info".into(),
            link: None,
            category: Some(MessageCategory::System),
            source_module: None,
            channels: vec![Channel::InApp],
        }
    }

    pub fn with_level(mut self, level: impl Into<String>) -> Self {
        self.level = level.into();
        self
    }

    pub fn with_link(mut self, link: impl Into<String>) -> Self {
        self.link = Some(link.into());
        self
    }

    pub fn with_category(mut self, category: MessageCategory) -> Self {
        self.category = Some(category);
        self
    }

    pub fn with_source(mut self, module_id: impl Into<String>) -> Self {
        self.source_module = Some(module_id.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampaignRequest {
    pub title: String,
    pub body: String,
    #[serde(default = "default_level")]
    pub level: String,
    pub link: Option<String>,
    /// Inbox category the fan-out lands in; defaults to `announce`.
    #[serde(default)]
    pub category: Option<MessageCategory>,
    pub audience: Audience,
    #[serde(default)]
    pub channels: Vec<Channel>,
    /// When set, send transitions this draft instead of creating a new campaign.
    #[serde(default)]
    pub draft_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampaignPreview {
    pub count: u64,
    pub sample: Vec<String>,
}

/// Outcome of a manual failed-delivery retry batch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetryOutcome {
    /// Deliveries reset to `pending` and re-queued (or sent inline).
    pub retried: u64,
    /// Re-queue attempts that errored before the channel was invoked.
    pub failed: u64,
    /// Rows ignored (not failed, missing payload/address, opted out, channel disabled).
    pub skipped: u64,
}

/// Which outbound channels the host currently exposes to operators.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelCapabilities {
    pub in_app: bool,
    pub email: bool,
    pub sms: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sms_disabled_reason: Option<String>,
}

impl Default for ChannelCapabilities {
    fn default() -> Self {
        Self {
            in_app: true,
            email: true,
            sms: true,
            sms_disabled_reason: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxMessage {
    pub id: String,
    pub user_id: String,
    pub title: String,
    pub body: String,
    pub level: String,
    pub link: Option<String>,
    pub category: String,
    pub campaign_id: Option<String>,
    pub source_module: Option<String>,
    pub read_at_unix: Option<u64>,
    pub created_at_unix: u64,
}

/// Resolve campaign audiences without depending on system impl.
pub trait AudienceResolver: Send + Sync {
    fn resolve_user_ids<'a>(&'a self, audience: &'a Audience) -> MsgFuture<'a, Vec<String>>;
}

/// Cross-module publish surface (in-app + optional channel fan-out).
pub trait MessagePublisher: Send + Sync {
    fn notify_user<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        key: &'a IdempotencyKey,
        req: NotifyRequest,
    ) -> MsgFuture<'a, String>;

    fn publish_campaign<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        key: &'a IdempotencyKey,
        req: CampaignRequest,
    ) -> MsgFuture<'a, String>;

    /// Resolve audience size + sample without sending.
    fn preview_campaign<'a>(
        &'a self,
        _ctx: &'a ModuleContext,
        req: &'a CampaignRequest,
    ) -> MsgFuture<'a, CampaignPreview> {
        let _ = req;
        Box::pin(async { Err(ApiError::Invalid("preview not supported".into())) })
    }

    /// Persist a draft campaign (no fan-out).
    fn save_draft<'a>(
        &'a self,
        _ctx: &'a ModuleContext,
        req: CampaignRequest,
    ) -> MsgFuture<'a, String> {
        let _ = req;
        Box::pin(async { Err(ApiError::Invalid("draft not supported".into())) })
    }

    /// Cancel a draft / queued / sending campaign.
    fn cancel_campaign<'a>(&'a self, _ctx: &'a ModuleContext, id: &'a str) -> MsgFuture<'a, ()> {
        let _ = id;
        Box::pin(async { Err(ApiError::Invalid("cancel not supported".into())) })
    }

    /// Re-queue failed channel deliveries (manual ops retry).
    fn retry_deliveries<'a>(
        &'a self,
        _ctx: &'a ModuleContext,
        _ids: &'a [String],
    ) -> MsgFuture<'a, RetryOutcome> {
        Box::pin(async { Err(ApiError::Invalid("retry not supported".into())) })
    }

    /// Operator-facing channel availability (hide disabled SMS in UI).
    fn channel_capabilities(&self) -> ChannelCapabilities {
        ChannelCapabilities::default()
    }
}

/// Resolved outbound addresses for a user (profile / contact source).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecipientContact {
    pub email: Option<String>,
    pub phone: Option<String>,
}

/// Look up email/phone before channel delivery (never invent addresses).
pub trait RecipientDirectory: Send + Sync {
    fn lookup<'a>(&'a self, user_id: &'a str) -> MsgFuture<'a, Option<RecipientContact>>;
}

/// Channel drivers (Log / SMTP / etc.). Host or module binds implementations.
pub trait EmailTransport: Send + Sync {
    fn send<'a>(&'a self, to: &'a str, subject: &'a str, body: &'a str) -> MsgFuture<'a, ()>;
}

/// Structured SMS payload (CN providers need sign + template code + params).
#[derive(Debug, Clone)]
pub struct SmsMessage {
    pub to: String,
    /// Free-text body (log / Twilio-style drivers).
    pub body: Option<String>,
    pub sign_name: Option<String>,
    pub template_code: Option<String>,
    pub template_params: std::collections::BTreeMap<String, String>,
}

impl SmsMessage {
    pub fn plain(to: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            to: to.into(),
            body: Some(body.into()),
            sign_name: None,
            template_code: None,
            template_params: std::collections::BTreeMap::new(),
        }
    }
}

pub trait SmsTransport: Send + Sync {
    fn send<'a>(&'a self, to: &'a str, body: &'a str) -> MsgFuture<'a, ()>;

    /// When false, operators must hide/disable the SMS channel in UI.
    fn enabled(&self) -> bool {
        true
    }

    /// Human-readable reason when [`SmsTransport::enabled`] is false.
    fn disabled_reason(&self) -> Option<&str> {
        None
    }

    /// Template-aware send; default falls back to [`SmsTransport::send`] using `body`
    /// or a JSON rendering of template fields.
    fn send_message<'a>(&'a self, msg: &'a SmsMessage) -> MsgFuture<'a, ()> {
        Box::pin(async move {
            if let Some(body) = msg.body.as_deref() {
                return self.send(&msg.to, body).await;
            }
            let fallback = format!(
                "template={} sign={} params={}",
                msg.template_code.as_deref().unwrap_or(""),
                msg.sign_name.as_deref().unwrap_or(""),
                serde_json::to_string(&msg.template_params).unwrap_or_default()
            );
            self.send(&msg.to, &fallback).await
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationChannel {
    Email,
    Sms,
}

impl VerificationChannel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::Sms => "sms",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationDeliveryMode {
    Live,
    Test,
}

#[derive(Clone, PartialEq, Eq)]
pub struct VerificationRequest {
    pub channel: VerificationChannel,
    pub challenge_key: String,
    pub destination: String,
    pub code: String,
    pub expires_in_secs: u64,
}

impl std::fmt::Debug for VerificationRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("VerificationRequest")
            .field("channel", &self.channel)
            .field("challenge_key", &self.challenge_key)
            .field("destination", &self.destination)
            .field("code", &"[REDACTED]")
            .field("expires_in_secs", &self.expires_in_secs)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationDeliveryReceipt {
    pub mode: VerificationDeliveryMode,
    pub provider_request_id: Option<String>,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum VerificationDeliveryError {
    #[error("verification channel disabled: {0}")]
    Disabled(String),
    #[error("invalid verification destination: {0}")]
    InvalidDestination(String),
    #[error("verification provider outcome unknown: {0}")]
    OutcomeUnknown(String),
    #[error("verification provider rejected request: {code}")]
    ProviderRejected {
        code: String,
        request_id: Option<String>,
    },
    #[error("verification provider unavailable: {0}")]
    ProviderUnavailable(String),
    #[error("invalid verification provider configuration: {0}")]
    InvalidConfiguration(String),
}

pub trait VerificationDelivery: Send + Sync {
    fn channel(&self) -> VerificationChannel;
    fn select_mode<'a>(
        &'a self,
        _destination: &'a str,
    ) -> VerificationFuture<'a, VerificationDeliveryMode> {
        Box::pin(async { Ok(VerificationDeliveryMode::Live) })
    }
    fn send<'a>(
        &'a self,
        request: &'a VerificationRequest,
    ) -> VerificationFuture<'a, VerificationDeliveryReceipt>;
}

pub fn select_verification_delivery(
    test_mode: bool,
    test_recipients: &[String],
    destination: &str,
) -> VerificationDeliveryMode {
    if test_mode
        || test_recipients
            .iter()
            .any(|recipient| recipient == destination)
    {
        VerificationDeliveryMode::Test
    } else {
        VerificationDeliveryMode::Live
    }
}

pub fn normalize_verification_destination(
    channel: VerificationChannel,
    raw: &str,
) -> Result<String, String> {
    match channel {
        VerificationChannel::Email => {
            let email = raw.trim().to_ascii_lowercase();
            if !email_address::EmailAddress::is_valid(&email) {
                return Err("invalid email address".into());
            }
            Ok(email)
        }
        VerificationChannel::Sms => {
            let mut normalized = String::with_capacity(raw.len());
            for character in raw.trim().chars() {
                if character.is_ascii_digit() {
                    normalized.push(character);
                } else if character == '+' && normalized.is_empty() {
                    normalized.push('+');
                } else if matches!(character, ' ' | '-' | '(' | ')' | '.') {
                    continue;
                } else {
                    return Err("invalid mobile number".into());
                }
            }
            let digits = normalized.strip_prefix('+').unwrap_or(&normalized);
            if digits.len() < 6 || digits.len() > 15 {
                return Err("invalid mobile number".into());
            }
            Ok(normalized)
        }
    }
}
