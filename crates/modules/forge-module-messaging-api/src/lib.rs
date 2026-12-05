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
    pub audience: Audience,
    #[serde(default)]
    pub channels: Vec<Channel>,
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
}

/// Channel drivers (Log / SMTP / etc.). Host or module binds implementations.
pub trait EmailTransport: Send + Sync {
    fn send<'a>(
        &'a self,
        to: &'a str,
        subject: &'a str,
        body: &'a str,
    ) -> MsgFuture<'a, ()>;
}

pub trait SmsTransport: Send + Sync {
    fn send<'a>(&'a self, to: &'a str, body: &'a str) -> MsgFuture<'a, ()>;
}
