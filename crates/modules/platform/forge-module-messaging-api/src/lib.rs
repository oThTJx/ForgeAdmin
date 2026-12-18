//! Messaging contract surface. Other modules may depend on this crate only.

use forge_kernel::core::{IdempotencyKey, ModuleContext};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;
use thiserror::Error;

pub const MODULE_ID: &str = "forge.module.messaging";

/// Identity namespace for a message recipient. Operator and member ids do not share a space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipientKind {
    Operator,
    Member,
}

impl Default for RecipientKind {
    /// Operator is the historical meaning of an untyped recipient.
    fn default() -> Self {
        Self::Operator
    }
}

impl RecipientKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Operator => "operator",
            Self::Member => "member",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "member" => Self::Member,
            _ => Self::Operator,
        }
    }
}

/// Typed recipient used by inbox / delivery / preference scopes.
///
/// `tenant_id` is part of the recipient identity (ADR-031 §1): an inbox row,
/// delivery, opt-out and preference belong to exactly one tenant. The
/// `operator` / `member` constructors stamp the reserved single-tenant id and
/// exist for single-tenant hosts and tests; multi-tenant callers must use
/// `operator_in` / `member_in` with the trusted tenant.
/// Resource domain for inbox/notification rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxDataScope {
    Deployment,
    #[default]
    Tenant,
}

impl InboxDataScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Deployment => "deployment",
            Self::Tenant => "tenant",
        }
    }
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "deployment" => Some(Self::Deployment),
            "tenant" => Some(Self::Tenant),
            _ => None,
        }
    }
    pub fn parse_or_tenant(raw: &str) -> Self {
        Self::parse(raw).unwrap_or(Self::Tenant)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Recipient {
    pub kind: RecipientKind,
    pub id: String,
    #[serde(default)]
    pub data_scope: InboxDataScope,
    #[serde(default = "single_tenant_id")]
    pub tenant_id: String,
}

fn single_tenant_id() -> String {
    forge_kernel::core::SINGLE_TENANT_ID.to_string()
}

impl Recipient {
    pub fn operator(id: impl Into<String>) -> Self {
        Self::operator_in(single_tenant_id(), id)
    }

    pub fn member(id: impl Into<String>) -> Self {
        Self::member_in(single_tenant_id(), id)
    }

    pub fn operator_in(tenant_id: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            kind: RecipientKind::Operator,
            id: id.into(),
            data_scope: InboxDataScope::Tenant,
            tenant_id: tenant_id.into(),
        }
    }

    pub fn member_in(tenant_id: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            kind: RecipientKind::Member,
            id: id.into(),
            data_scope: InboxDataScope::Tenant,
            tenant_id: tenant_id.into(),
        }
    }

    pub fn operator_deployment(id: impl Into<String>) -> Self {
        Self {
            kind: RecipientKind::Operator,
            id: id.into(),
            data_scope: InboxDataScope::Deployment,
            tenant_id: String::new(),
        }
    }

    /// Rebind the recipient to a trusted tenant (never from payload guesswork).
    pub fn with_tenant(mut self, tenant_id: impl Into<String>) -> Self {
        self.data_scope = InboxDataScope::Tenant;
        self.tenant_id = tenant_id.into();
        self
    }
}

/// Product preference for a (category, channel) pair. Distinct from compliance opt-out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreferenceState {
    Allowed,
    Denied,
}

impl PreferenceState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Denied => "denied",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "allowed" => Some(Self::Allowed),
            "denied" => Some(Self::Denied),
            _ => None,
        }
    }
}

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
    /// The capability is not available in this host (HTTP 503, not 500).
    #[error("unavailable: {0}")]
    Unavailable(String),
    #[error("internal: {0}")]
    Internal(String),
}

pub type MsgFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, ApiError>> + Send + 'a>>;

pub type VerificationFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, VerificationDeliveryError>> + Send + 'a>>;

pub type SendFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, SendError>> + Send + 'a>>;

pub type TemplateFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, ApiError>> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    InApp,
    Email,
    Sms,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InApp => "in_app",
            Self::Email => "email",
            Self::Sms => "sms",
        }
    }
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

    /// Compliance class derived from the inbox category.
    pub fn intent(self) -> MessageIntent {
        match self {
            Self::Announce => MessageIntent::Marketing,
            Self::System | Self::Security | Self::Ops | Self::Biz => MessageIntent::Transactional,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageIntent {
    Transactional,
    Marketing,
}

impl MessageIntent {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Transactional => "transactional",
            Self::Marketing => "marketing",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "marketing" => Self::Marketing,
            _ => Self::Transactional,
        }
    }

    pub fn is_marketing(self) -> bool {
        matches!(self, Self::Marketing)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageLocale {
    #[default]
    Zh,
    En,
}

impl MessageLocale {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Zh => "zh",
            Self::En => "en",
        }
    }

    /// BCP-47 form used by the web UI and member profile.
    pub fn bcp47(self) -> &'static str {
        match self {
            Self::Zh => "zh-CN",
            Self::En => "en-US",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "zh" | "zh-cn" | "zh_cn" => Some(Self::Zh),
            "en" | "en-us" | "en_us" => Some(Self::En),
            _ => None,
        }
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AddressError {
    #[error("channel has no address")]
    NoAddress,
    #[error("invalid email address")]
    InvalidEmail,
    #[error("invalid mobile number")]
    InvalidPhone,
}

/// Normalize an outbound address so suppression, delivery, and verification
/// cannot disagree about the same recipient.
pub fn normalize_address(channel: Channel, raw: &str) -> Result<String, AddressError> {
    match channel {
        Channel::InApp => Err(AddressError::NoAddress),
        Channel::Email => {
            let email = raw.trim().to_ascii_lowercase();
            if email.is_empty() || !email_address::EmailAddress::is_valid(&email) {
                return Err(AddressError::InvalidEmail);
            }
            Ok(email)
        }
        Channel::Sms => {
            let mut normalized = String::with_capacity(raw.len());
            for character in raw.trim().chars() {
                if character.is_ascii_digit() {
                    normalized.push(character);
                } else if character == '+' && normalized.is_empty() {
                    normalized.push('+');
                } else if matches!(character, ' ' | '-' | '(' | ')' | '.') {
                    continue;
                } else {
                    return Err(AddressError::InvalidPhone);
                }
            }
            let digits = normalized.strip_prefix('+').unwrap_or(&normalized);
            if digits.len() < 6 || digits.len() > 15 || digits.is_empty() {
                return Err(AddressError::InvalidPhone);
            }
            Ok(normalized)
        }
    }
}

/// Identity of a bound channel driver, used for capability reporting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SenderInfo {
    pub driver: String,
    pub configured: bool,
    pub reason: Option<String>,
}

impl SenderInfo {
    pub fn configured(driver: impl Into<String>) -> Self {
        Self {
            driver: driver.into(),
            configured: true,
            reason: None,
        }
    }

    pub fn unavailable(driver: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            driver: driver.into(),
            configured: false,
            reason: Some(reason.into()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendErrorClass {
    Permanent,
    Transient,
    RateLimited,
    UnknownOutcome,
    Disabled,
}

impl SendErrorClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Permanent => "permanent",
            Self::Transient => "transient",
            Self::RateLimited => "rate_limited",
            Self::UnknownOutcome => "unknown",
            Self::Disabled => "disabled",
        }
    }

    /// Terminal classes never auto-retry.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Permanent | Self::Disabled | Self::UnknownOutcome
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendError {
    pub class: SendErrorClass,
    pub code: Option<String>,
    pub message: String,
    pub retry_after: Option<Duration>,
}

impl SendError {
    pub fn new(class: SendErrorClass, message: impl Into<String>) -> Self {
        Self {
            class,
            code: None,
            message: message.into(),
            retry_after: None,
        }
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    pub fn with_retry_after(mut self, retry_after: Duration) -> Self {
        self.retry_after = Some(retry_after);
        self
    }
}

impl std::fmt::Display for SendError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.class.as_str(), self.message)
    }
}

impl std::error::Error for SendError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryReceipt {
    pub provider_message_id: Option<String>,
}

impl DeliveryReceipt {
    pub fn accepted(provider_message_id: Option<String>) -> Self {
        Self {
            provider_message_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListUnsubscribe {
    pub url: String,
    pub one_click: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailMessage {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub html: Option<String>,
    pub reply_to: Option<String>,
    pub list_unsubscribe: Option<ListUnsubscribe>,
    pub auto_submitted: bool,
    pub message_id: Option<String>,
}

/// Channel drivers (Log / SMTP / vendor). The host binds implementations.
pub trait EmailTransport: Send + Sync {
    fn sender(&self) -> SenderInfo;
    fn send<'a>(&'a self, message: &'a EmailMessage) -> SendFuture<'a, DeliveryReceipt>;
}

/// Structured SMS payload. CN providers require a sign name, an approved
/// template code, and keyed parameters (Aliyun uses a JSON object).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmsMessage {
    pub to: String,
    pub template_code: String,
    pub params: Vec<(String, String)>,
    /// Rendered human-readable body for logs and the template preview.
    pub text: String,
    pub sign_name: Option<String>,
}

impl SmsMessage {
    pub fn new(
        to: impl Into<String>,
        template_code: impl Into<String>,
        params: Vec<(String, String)>,
    ) -> Self {
        Self {
            to: to.into(),
            template_code: template_code.into(),
            params,
            text: String::new(),
            sign_name: None,
        }
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }

    pub fn with_sign_name(mut self, sign_name: impl Into<String>) -> Self {
        self.sign_name = Some(sign_name.into());
        self
    }

    pub fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

pub trait SmsTransport: Send + Sync {
    fn sender(&self) -> SenderInfo;
    fn send_message<'a>(&'a self, message: &'a SmsMessage) -> SendFuture<'a, DeliveryReceipt>;
}

/// Declared opt-out mechanism for a marketing SMS template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SmsOptOut {
    /// Provider template carries the unsubscribe URL in this parameter.
    Link { param_key: String },
    /// Provider/carrier keyword mechanism — **product gap**: wire format is kept
    /// for forward compatibility, but outbound validation rejects it until a
    /// real STOP/keyword webhook exists.
    CarrierKeyword,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsTemplateMapping {
    pub provider_key: String,
    pub template_code: String,
    pub param_keys: Vec<String>,
    #[serde(default)]
    pub opt_out: Option<SmsOptOut>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageTemplate {
    pub id: String,
    /// Owning tenant (ADR-031 §1); templates are tenant-owned rows.
    #[serde(default = "single_tenant_id")]
    pub tenant_id: String,
    pub template_key: String,
    pub channel: Channel,
    pub locale: MessageLocale,
    pub category: MessageCategory,
    pub intent: MessageIntent,
    pub subject: Option<String>,
    pub text_body: String,
    pub html_body: Option<String>,
    pub variables: Vec<String>,
    pub sms_mapping: Option<SmsTemplateMapping>,
    pub enabled: bool,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedMessage {
    pub subject: Option<String>,
    pub text: String,
    pub html: Option<String>,
    pub sms_mapping: Option<SmsTemplateMapping>,
}

/// Server-side template rendering. Adapters use it so a request never carries
/// a subject or body supplied by a client.
pub trait TemplateCatalog: Send + Sync {
    /// Render a template inside one tenant. The tenant is always a trusted
    /// argument (caller context / row owner), never request payload.
    fn render<'a>(
        &'a self,
        key: &'a str,
        channel: Channel,
        locale: MessageLocale,
        tenant_id: &'a str,
        vars: &'a BTreeMap<String, String>,
    ) -> TemplateFuture<'a, RenderedMessage>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelCapability {
    pub configured: bool,
    pub driver: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub supports_transactional: bool,
    pub supports_marketing: bool,
}

impl ChannelCapability {
    pub fn unconfigured(driver: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            configured: false,
            driver: driver.into(),
            reason: Some(reason.into()),
            supports_transactional: false,
            supports_marketing: false,
        }
    }

    pub fn from_sender(sender: SenderInfo) -> Self {
        Self {
            configured: sender.configured,
            driver: sender.driver,
            reason: sender.reason,
            supports_transactional: sender.configured,
            supports_marketing: false,
        }
    }
}

/// Which outbound channels the host currently exposes, and for which intent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelCapabilities {
    pub in_app: ChannelCapability,
    pub email: ChannelCapability,
    pub sms: ChannelCapability,
}

impl Default for ChannelCapabilities {
    fn default() -> Self {
        Self {
            in_app: ChannelCapability {
                configured: true,
                driver: "in_app".into(),
                reason: None,
                supports_transactional: true,
                supports_marketing: true,
            },
            email: ChannelCapability::unconfigured("log", "email driver is not configured"),
            sms: ChannelCapability::unconfigured("disabled", "SMS driver is not configured"),
        }
    }
}

impl ChannelCapabilities {
    pub fn get(&self, channel: Channel) -> &ChannelCapability {
        match channel {
            Channel::InApp => &self.in_app,
            Channel::Email => &self.email,
            Channel::Sms => &self.sms,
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

/// Notify one recipient in **any** identity space.
///
/// This is the C-end counterpart of [`NotifyRequest`]: the recipient carries its
/// kind, so inbox rows, delivery rows and address resolution all stay inside the
/// same identity space. `NotifyRequest` remains the operator-only fast path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipientNotifyRequest {
    pub recipient: Recipient,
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
    #[serde(default)]
    pub locale: Option<MessageLocale>,
    /// Business SMS template key (required when `channels` includes SMS).
    #[serde(default)]
    pub sms_template_key: Option<String>,
    /// Provider template parameter values keyed by mapping `param_keys`.
    #[serde(default)]
    pub sms_params: BTreeMap<String, String>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxMessage {
    pub id: String,
    #[serde(default)]
    pub data_scope: InboxDataScope,
    #[serde(default = "default_operator_tenant")]
    pub tenant_id: String,
    pub user_id: String,
    #[serde(default = "default_operator_kind")]
    pub recipient_kind: String,
    pub title: String,
    pub body: String,
    pub level: String,
    pub link: Option<String>,
    pub category: String,
    pub campaign_id: Option<String>,
    pub source_module: Option<String>,
    pub read_at_unix: Option<u64>,
    pub created_at_unix: u64,
    /// Monotonic per-table cursor for gap catch-up (`list_since` / realtime.gap).
    #[serde(default)]
    pub seq: i64,
}

fn default_operator_kind() -> String {
    RecipientKind::Operator.as_str().into()
}

fn default_operator_tenant() -> String {
    single_tenant_id()
}

/// Resolve campaign audiences without depending on system impl.
///
/// `tenant` is the actor's session tenant when `FORGE_TENANT_MODE=multi`.
/// Resolvers must confine `Audience::All` / Roles / Depts to that tenant and
/// must not expand cross-tenant `Audience::Users` ids. Pass `None` for
/// deployment-wide resolution (`off` mode or platform-wide jobs).
pub trait AudienceResolver: Send + Sync {
    fn resolve_user_ids<'a>(
        &'a self,
        audience: &'a Audience,
        tenant: Option<&'a str>,
    ) -> MsgFuture<'a, Vec<String>>;
}

/// Cross-module publish surface (in-app + optional channel fan-out).
pub trait MessagePublisher: Send + Sync {
    fn notify_user<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        key: &'a IdempotencyKey,
        req: NotifyRequest,
    ) -> MsgFuture<'a, String>;

    /// Notify one recipient in any identity space. Required (no default) so a
    /// publisher cannot silently support only operator users.
    fn notify_recipient<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        key: &'a IdempotencyKey,
        req: RecipientNotifyRequest,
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

    /// Operator-facing channel availability. Async because the truth depends on
    /// the template store, not on a startup snapshot.
    fn channel_capabilities(&self) -> MsgFuture<'_, ChannelCapabilities> {
        Box::pin(async { Ok(ChannelCapabilities::default()) })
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

    /// Kind-aware lookup. Defaults to the untyped path so single-identity hosts
    /// keep working; a host that serves more than one identity space (operator
    /// accounts and C-end members) overrides this and dispatches on the kind.
    fn lookup_recipient<'a>(
        &'a self,
        recipient: &'a crate::Recipient,
    ) -> MsgFuture<'a, Option<RecipientContact>> {
        self.lookup(&recipient.id)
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

    pub fn channel(self) -> Channel {
        match self {
            Self::Email => Channel::Email,
            Self::Sms => Channel::Sms,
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
    /// Trusted tenant of the challenge/owner; never request payload.
    pub tenant_id: String,
    pub challenge_key: String,
    pub destination: String,
    pub code: String,
    pub expires_in_secs: u64,
    pub locale: MessageLocale,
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
            .field("locale", &self.locale)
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
    normalize_address(channel.channel(), raw).map_err(|error| error.to_string())
}
