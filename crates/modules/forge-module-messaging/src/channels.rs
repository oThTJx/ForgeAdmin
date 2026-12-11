//! Default log / disabled channel transports (SMTP lives in `forge-messaging-smtp`).

use forge_module_messaging_api::{
  normalize_address, ApiError, Channel, DeliveryReceipt, EmailMessage, EmailTransport, MsgFuture,
  Recipient, RecipientContact, RecipientDirectory, RecipientKind, SendError, SendErrorClass,
  SendFuture, SenderInfo, SmsMessage, SmsTransport,
};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
pub struct LogEmailTransport;

impl EmailTransport for LogEmailTransport {
    fn sender(&self) -> SenderInfo {
        SenderInfo::unavailable("log", "SMTP is not configured")
    }

    fn send<'a>(&'a self, message: &'a EmailMessage) -> SendFuture<'a, DeliveryReceipt> {
        Box::pin(async move {
            tracing::info!(
                channel = "email",
                to = %mask_address(Channel::Email, &message.to),
                subject = %message.subject,
                "messaging deliver (log)"
            );
            Ok(DeliveryReceipt::accepted(None))
        })
    }
}

/// Deterministic failing email driver for tests.
pub struct FailEmailTransport {
    pub class: SendErrorClass,
    pub message: String,
}

impl FailEmailTransport {
    pub fn new(class: SendErrorClass, message: impl Into<String>) -> Self {
        Self {
            class,
            message: message.into(),
        }
    }

}

/// Failing email driver that carries `retry_after` for rate-limit tests.
pub struct RateLimitedEmailTransport {
    pub retry_after_secs: u64,
}

impl EmailTransport for RateLimitedEmailTransport {
    fn sender(&self) -> SenderInfo {
        SenderInfo::configured("fail")
    }

    fn send<'a>(&'a self, _message: &'a EmailMessage) -> SendFuture<'a, DeliveryReceipt> {
        let secs = self.retry_after_secs;
        Box::pin(async move {
            Err(SendError::new(SendErrorClass::RateLimited, "rate limited")
                .with_retry_after(std::time::Duration::from_secs(secs)))
        })
    }
}

impl EmailTransport for FailEmailTransport {
    fn sender(&self) -> SenderInfo {
        SenderInfo::configured("fail")
    }

    fn send<'a>(&'a self, _message: &'a EmailMessage) -> SendFuture<'a, DeliveryReceipt> {
        Box::pin(async move { Err(SendError::new(self.class, self.message.clone())) })
    }
}

#[derive(Default)]
pub struct LogSmsTransport;

impl SmsTransport for LogSmsTransport {
    fn sender(&self) -> SenderInfo {
        SenderInfo::unavailable("log", "SMS is not configured")
    }

    fn send_message<'a>(
        &'a self,
        message: &'a SmsMessage,
    ) -> SendFuture<'a, DeliveryReceipt> {
        Box::pin(async move {
            tracing::info!(
                channel = "sms",
                to = %mask_address(Channel::Sms, &message.to),
                template = %message.template_code,
                "messaging deliver (log)"
            );
            Ok(DeliveryReceipt::accepted(None))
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
    fn sender(&self) -> SenderInfo {
        SenderInfo::unavailable("disabled", self.reason.clone())
    }

    fn send_message<'a>(
        &'a self,
        _message: &'a SmsMessage,
    ) -> SendFuture<'a, DeliveryReceipt> {
        Box::pin(async move {
            Err(SendError::new(
                SendErrorClass::Disabled,
                format!("SMS channel disabled: {}", self.reason),
            ))
        })
    }
}

/// Mask an address for logs: never emit a full email or phone number.
pub fn mask_address(channel: Channel, address: &str) -> String {
    match channel {
        Channel::InApp => "[in-app]".into(),
        Channel::Email => match address.split_once('@') {
            Some((user, domain)) => format!(
                "{}***@{}",
                user.chars().next().unwrap_or('*'),
                domain
            ),
            None => "***".into(),
        },
        Channel::Sms => {
            let normalized = normalize_address(Channel::Sms, address).unwrap_or_default();
            let chars: Vec<char> = normalized.chars().collect();
            if chars.len() < 8 {
                "***".into()
            } else {
                let head: String = chars.iter().take(5).collect();
                let tail: String = chars.iter().skip(chars.len() - 4).collect();
                format!("{head}****{tail}")
            }
        }
    }
}

/// Channel-agnostic address mask for Admin delivery JSON / CSV.
pub fn mask_delivery_address(raw: &str) -> String {
    if raw.contains('@') {
        mask_address(Channel::Email, raw)
    } else {
        mask_address(Channel::Sms, raw)
    }
}

/// Mask delivery error text so addresses / long digit runs never leave the API.
pub fn mask_error(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains('@') {
        return mask_address(Channel::Email, trimmed);
    }
    let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 7 {
        return mask_address(Channel::Sms, &digits);
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 6 {
        "***".into()
    } else {
        format!("{}***", chars.iter().take(4).collect::<String>())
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

/// Dispatch address lookup by [`RecipientKind`] (operator vs member backends).
pub struct KindDispatchDirectory {
    pub operator: Arc<dyn RecipientDirectory>,
    pub member: Arc<dyn RecipientDirectory>,
}

impl KindDispatchDirectory {
    pub fn new(
        operator: Arc<dyn RecipientDirectory>,
        member: Arc<dyn RecipientDirectory>,
    ) -> Self {
        Self { operator, member }
    }

    pub fn lookup_kind<'a>(
        &'a self,
        kind: RecipientKind,
        id: &'a str,
    ) -> MsgFuture<'a, Option<RecipientContact>> {
        match kind {
            RecipientKind::Operator => self.operator.lookup(id),
            RecipientKind::Member => self.member.lookup(id),
        }
    }
}

impl RecipientDirectory for KindDispatchDirectory {
    fn lookup<'a>(&'a self, user_id: &'a str) -> MsgFuture<'a, Option<RecipientContact>> {
        // Legacy callers (operator campaigns) keep using the operator directory.
        self.operator.lookup(user_id)
    }

    fn lookup_recipient<'a>(
        &'a self,
        recipient: &'a Recipient,
    ) -> MsgFuture<'a, Option<RecipientContact>> {
        match recipient.kind {
            RecipientKind::Operator => self.operator.lookup(&recipient.id),
            RecipientKind::Member => self.member.lookup(&recipient.id),
        }
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_delivery_address_hides_email_local_part() {
        assert_eq!(
            mask_delivery_address("alice@example.com"),
            "a***@example.com"
        );
    }

    #[test]
    fn mask_error_redacts_embedded_email() {
        let masked = mask_error("smtp failed for alice@example.com");
        assert!(!masked.contains("alice@example.com"));
        assert!(masked.contains('@'));
    }
}
