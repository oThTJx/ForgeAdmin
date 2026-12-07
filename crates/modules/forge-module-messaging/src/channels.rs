//! Default log / disabled channel transports (SMTP lives in `forge-messaging-smtp`).

use forge_module_messaging_api::{
    ApiError, EmailTransport, MsgFuture, RecipientContact, RecipientDirectory, SmsTransport,
};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
pub struct LogEmailTransport;

impl EmailTransport for LogEmailTransport {
    fn send<'a>(&'a self, to: &'a str, subject: &'a str, _body: &'a str) -> MsgFuture<'a, ()> {
        Box::pin(async move {
            tracing::info!(channel = "email", %to, %subject, "messaging deliver (log)");
            Ok::<(), ApiError>(())
        })
    }
}

/// Deterministic failing email driver for tests.
pub struct FailEmailTransport {
    pub message: String,
}

impl FailEmailTransport {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl EmailTransport for FailEmailTransport {
    fn send<'a>(&'a self, _to: &'a str, _subject: &'a str, _body: &'a str) -> MsgFuture<'a, ()> {
        Box::pin(async move { Err(ApiError::Internal(self.message.clone())) })
    }
}

#[derive(Default)]
pub struct LogSmsTransport;

impl SmsTransport for LogSmsTransport {
    fn send<'a>(&'a self, to: &'a str, _body: &'a str) -> MsgFuture<'a, ()> {
        Box::pin(async move {
            tracing::info!(channel = "sms", %to, "messaging deliver (log)");
            Ok::<(), ApiError>(())
        })
    }
}

/// SMS channel explicitly off — UI must hide it and send paths must fail closed.
pub struct DisabledSmsTransport {
    reason: String,
}

impl DisabledSmsTransport {
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl Default for DisabledSmsTransport {
    fn default() -> Self {
        Self::new("SMS is disabled until an Aliyun/Tencent SMS integration is applied")
    }
}

impl SmsTransport for DisabledSmsTransport {
    fn send<'a>(&'a self, _to: &'a str, _body: &'a str) -> MsgFuture<'a, ()> {
        Box::pin(async move {
            Err(ApiError::Invalid(format!(
                "SMS channel disabled: {}",
                self.reason
            )))
        })
    }

    fn enabled(&self) -> bool {
        false
    }

    fn disabled_reason(&self) -> Option<&str> {
        Some(self.reason.as_str())
    }
}

/// Empty directory — every lookup misses (forces missing-address failure paths).
#[derive(Default)]
pub struct EmptyRecipientDirectory;

impl RecipientDirectory for EmptyRecipientDirectory {
    fn lookup<'a>(&'a self, _user_id: &'a str) -> MsgFuture<'a, Option<RecipientContact>> {
        Box::pin(async { Ok(None) })
    }
}

/// In-memory map for tests / demos.
pub struct MapRecipientDirectory {
    contacts: HashMap<String, RecipientContact>,
}

impl MapRecipientDirectory {
    pub fn new(contacts: HashMap<String, RecipientContact>) -> Self {
        Self { contacts }
    }

    pub fn from_pairs(
        pairs: impl IntoIterator<Item = (impl Into<String>, RecipientContact)>,
    ) -> Self {
        Self {
            contacts: pairs.into_iter().map(|(k, v)| (k.into(), v)).collect(),
        }
    }
}

impl RecipientDirectory for MapRecipientDirectory {
    fn lookup<'a>(&'a self, user_id: &'a str) -> MsgFuture<'a, Option<RecipientContact>> {
        let found = self.contacts.get(user_id).cloned();
        Box::pin(async move { Ok(found) })
    }
}

pub type SharedRecipients = Arc<dyn RecipientDirectory>;

/// Reads `email` and `phone`/`mobile` from [`forge_kernel::core::AttrMap`] on the account.
pub struct AttrRecipientDirectory {
    users: Arc<dyn forge_auth::UserDirectory>,
}

impl AttrRecipientDirectory {
    pub fn new(users: Arc<dyn forge_auth::UserDirectory>) -> Self {
        Self { users }
    }
}

impl RecipientDirectory for AttrRecipientDirectory {
    fn lookup<'a>(&'a self, user_id: &'a str) -> MsgFuture<'a, Option<RecipientContact>> {
        Box::pin(async move {
            let Some(account) = self
                .users
                .find_by_id(user_id)
                .await
                .map_err(|e| ApiError::Internal(e.to_string()))?
            else {
                return Ok(None);
            };
            if account.deleted {
                return Ok(None);
            }
            let email = account
                .attrs
                .get("email")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let phone = account
                .attrs
                .get("phone")
                .or_else(|| account.attrs.get("mobile"))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            if email.is_none() && phone.is_none() {
                return Ok(None);
            }
            Ok(Some(RecipientContact { email, phone }))
        })
    }
}
