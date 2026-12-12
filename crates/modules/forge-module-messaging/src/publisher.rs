//! MessagePublisher implementation.

use crate::campaign::{
    new_campaign_id, new_delivery_id, CampaignRecord, CampaignStore, DeliveryRecord,
    MemoryRecipientSnapshotStore, RecipientSnapshotStore,
};
use crate::hub::RealtimeHub;
use crate::idempotency::{
    payload_hash_json, ClaimOutcome, IdempotencyStore, MemoryIdempotencyStore, SCOPE_CAMPAIGN,
    SCOPE_NOTIFY,
};
use crate::inbox::{InboxRecord, InboxStore};
use crate::link::validate_in_app_link;
use crate::suppress::SuppressionStore;
use crate::templates::{
    campaign_email_payload_async, rendered_email_json, rendered_sms_json, require_sms_mapping,
    sms_delivery_params, TemplateService, TemplateStore,
};
use crate::unsubscribe::{Decision, MessagingPolicy};
use forge_module_messaging_api::TemplateCatalog;
use forge_jobs::{JobEnvelope, JobQueue};
use forge_kernel::core::{IdempotencyKey, ModuleContext};
use forge_module_messaging_api::{
    ApiError, Audience, AudienceResolver, CampaignPreview, CampaignRequest, Channel,
    ChannelCapabilities, ChannelCapability, EmailMessage, EmailTransport, ListUnsubscribe,
      MessageCategory, MessageIntent, MessageLocale, MessagePublisher, MsgFuture, NotifyRequest,
      MemberAudience, MemberAudienceResolver, MemberCampaignRequest, Recipient, RecipientDirectory,
      RecipientKind, RecipientNotifyRequest, RetryOutcome, SendError, SendErrorClass, SenderInfo,
      SmsMessage, SmsTransport,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Recipients processed per yield so large audiences never block a request forever.
pub const FANOUT_CHUNK_SIZE: usize = 50;
/// Keyset page size for async snapshot fan-out (`messaging.fanout`).
pub const FANOUT_PAGE_SIZE: u64 = 250;
/// Hard cap on frozen campaign recipients.
pub const MAX_SNAPSHOT_RECIPIENTS: usize = 50_000;
const PREVIEW_SAMPLE: usize = 10;

/// Scope key distinguishing operator vs member deliveries for the same id string.
pub fn delivery_scope_key(
    kind: RecipientKind,
    campaign_id: &str,
    recipient_id: &str,
) -> String {
    format!("{}\0{}\0{}", kind.as_str(), campaign_id, recipient_id)
}

/// Stable inbox id so fan-out chunk replays never duplicate rows.
pub fn deterministic_inbox_id(
    kind: RecipientKind,
    campaign_id: &str,
    recipient_id: &str,
) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(
        format!(
            "campaign\0{}\0{}\0{}",
            kind.as_str(),
            campaign_id,
            recipient_id
        )
        .as_bytes(),
    );
    format!(
        "n{}",
        digest
            .iter()
            .take(16)
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

/// Stable delivery id for `(campaign, kind, user, channel)` scope inserts.
pub fn deterministic_delivery_id(
    kind: RecipientKind,
    campaign_id: &str,
    recipient_id: &str,
    channel: &str,
) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(
        format!(
            "delivery\0{}\0{}\0{}\0{}",
            kind.as_str(),
            campaign_id,
            recipient_id,
            channel
        )
        .as_bytes(),
    );
    format!(
        "d{}",
        digest
            .iter()
            .take(16)
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub struct MessagingService {
    inbox: Arc<dyn InboxStore>,
    campaigns: Arc<dyn CampaignStore>,
    audience: Arc<dyn AudienceResolver>,
    recipients: Arc<dyn RecipientDirectory>,
    suppressions: Arc<dyn SuppressionStore>,
    hub: Arc<RealtimeHub>,
    queue: Option<Arc<dyn JobQueue>>,
    email: Arc<dyn EmailTransport>,
    sms: Arc<dyn SmsTransport>,
    idempotency: Arc<dyn IdempotencyStore>,
    snapshot: Arc<dyn RecipientSnapshotStore>,
    templates: Arc<dyn TemplateCatalog>,
    template_store: Arc<dyn TemplateStore>,
    policy: Option<Arc<MessagingPolicy>>,
    /// Resolves C-end audiences; absent means member campaigns are refused (503).
    member_audience: Option<Arc<dyn MemberAudienceResolver>>,
}

pub struct MessagingServiceDeps {
    pub inbox: Arc<dyn InboxStore>,
    pub campaigns: Arc<dyn CampaignStore>,
    pub audience: Arc<dyn AudienceResolver>,
    pub recipients: Arc<dyn RecipientDirectory>,
    pub suppressions: Arc<dyn SuppressionStore>,
    pub hub: Arc<RealtimeHub>,
    pub queue: Option<Arc<dyn JobQueue>>,
    pub email: Arc<dyn EmailTransport>,
    pub sms: Arc<dyn SmsTransport>,
    pub idempotency: Arc<dyn IdempotencyStore>,
    pub snapshot: Arc<dyn RecipientSnapshotStore>,
    pub templates: Arc<dyn TemplateCatalog>,
    pub template_store: Arc<dyn TemplateStore>,
    pub policy: Option<Arc<MessagingPolicy>>,
    pub member_audience: Option<Arc<dyn MemberAudienceResolver>>,
}

impl MessagingService {
    pub fn new(deps: MessagingServiceDeps) -> Self {
        Self {
            inbox: deps.inbox,
            campaigns: deps.campaigns,
            audience: deps.audience,
            recipients: deps.recipients,
            suppressions: deps.suppressions,
            hub: deps.hub,
            queue: deps.queue,
            email: deps.email,
            sms: deps.sms,
            idempotency: deps.idempotency,
            snapshot: deps.snapshot,
            templates: deps.templates,
            template_store: deps.template_store,
            policy: deps.policy,
            member_audience: deps.member_audience,
        }
    }

    /// Positional assembly helper (host slots and tests). Prefer [`Self::new`]
    /// with [`MessagingServiceDeps`] in new code.
    #[allow(clippy::too_many_arguments)]
    pub fn from_parts(
        inbox: Arc<dyn InboxStore>,
        campaigns: Arc<dyn CampaignStore>,
        audience: Arc<dyn AudienceResolver>,
        recipients: Arc<dyn RecipientDirectory>,
        suppressions: Arc<dyn SuppressionStore>,
        hub: Arc<RealtimeHub>,
        queue: Option<Arc<dyn JobQueue>>,
        email: Arc<dyn EmailTransport>,
        sms: Arc<dyn SmsTransport>,
    ) -> Self {
        let templates = Arc::new(TemplateService::seeded_memory());
        let template_store = templates.store().clone();
        Self::new(MessagingServiceDeps {
            inbox,
            campaigns,
            audience,
            recipients,
            suppressions,
            hub,
            queue,
            email,
            sms,
            idempotency: Arc::new(MemoryIdempotencyStore::new()),
            snapshot: Arc::new(MemoryRecipientSnapshotStore::new()),
            templates,
            template_store,
            policy: None,
            member_audience: None,
        })
    }

    /// Shared notify pipeline: claim the idempotency key, write the inbox row in
    /// the recipient's own identity space, then fan out non-in-app channels with
    /// that same kind. `notify_user` and `notify_recipient` both land here.
    pub async fn notify_recipient_with_hash(
        &self,
        _ctx: &ModuleContext,
        key: &IdempotencyKey,
        req: RecipientNotifyRequest,
        hash: String,
    ) -> Result<String, ApiError> {
        if let Some(link) = req.link.as_deref() {
            validate_in_app_link(link).map_err(ApiError::Invalid)?;
        }
        let channels = if req.channels.is_empty() {
            vec![Channel::InApp]
        } else {
            req.channels.clone()
        };
        let now = unix_now();
        let recipient = req.recipient.clone();

        let mut inbox_row = None;
        if channels.contains(&Channel::InApp) {
            let mut row = InboxRecord::new(&recipient, &req.title, &req.body, now);
            row.level = req.level.clone();
            row.link = req.link.clone();
            row.category = req
                .category
                .unwrap_or(MessageCategory::System)
                .as_str()
                .into();
            row.source_module = req.source_module.clone();
            inbox_row = Some(row);
        }
        let subject_id = inbox_row
            .as_ref()
            .map(|r| r.id.clone())
            .unwrap_or_else(|| key.as_str().to_string());

        match self
            .idempotency
            .claim(SCOPE_NOTIFY, key.as_str(), &hash)
            .await
            .map_err(ApiError::Internal)?
        {
            ClaimOutcome::Replay { subject_id } => return Ok(subject_id),
            ClaimOutcome::InProgress => {
                return Err(ApiError::Conflict(
                    "Idempotency-Key claim already in progress".into(),
                ));
            }
            ClaimOutcome::Conflict => {
                return Err(ApiError::Conflict(
                    "Idempotency-Key already used with a different payload".into(),
                ));
            }
            ClaimOutcome::New => {}
        }

        let result = async {
            let mut notification_id = String::new();
            if let Some(row) = inbox_row {
                notification_id = row.id.clone();
                let inserted_seq = self
                    .inbox
                    .create_if_absent(row.clone())
                    .await
                    .map_err(ApiError::Internal)?;
                if let Some(seq) = inserted_seq {
                    self.hub.publish_notification(
                        &recipient.id,
                        json!({
                            "id": row.id,
                            "title": row.title,
                            "level": row.level,
                            "unread_hint": true,
                            "seq": seq,
                        }),
                    );
                }
            }
            for ch in channels.into_iter().filter(|c| *c != Channel::InApp) {
                self.deliver_channel(
                    ch,
                    recipient.kind,
                    &recipient.id,
                    &req.title,
                    &req.body,
                    None,
                    if notification_id.is_empty() {
                        None
                    } else {
                        Some(notification_id.clone())
                    },
                    now,
                )
                .await?;
            }
            self.idempotency
                .commit(SCOPE_NOTIFY, key.as_str(), &subject_id)
                .await
                .map_err(ApiError::Internal)?;
            Ok(subject_id.clone())
        }
        .await;

        if result.is_err() {
            let _ = self.idempotency.release(SCOPE_NOTIFY, key.as_str()).await;
        }
        result
    }

    pub fn hub(&self) -> &RealtimeHub {
        &self.hub
    }

    pub fn campaigns(&self) -> &Arc<dyn CampaignStore> {
        &self.campaigns
    }

    pub fn inbox(&self) -> &Arc<dyn InboxStore> {
        &self.inbox
    }

    async fn resolve_address(
        &self,
        ch: Channel,
        kind: RecipientKind,
        user_id: &str,
    ) -> Result<Option<String>, ApiError> {
        let recipient = Recipient {
            kind,
            id: user_id.to_string(),
        };
        let contact = self
            .recipients
            .lookup_recipient(&recipient)
            .await?
            .unwrap_or_default();
        Ok(match ch {
            Channel::Email => contact
                .email
                .filter(|s| !s.trim().is_empty())
                .map(|value| crate::suppress::normalize_suppression_address("email", &value)),
            Channel::Sms => contact
                .phone
                .filter(|s| !s.trim().is_empty())
                .map(|value| crate::suppress::normalize_suppression_address("sms", &value)),
            Channel::InApp => None,
        })
    }

    /// Deliver one channel attempt. Missing address / disabled SMS 閳?`failed`, never `sent`.
    async fn deliver_channel(
        &self,
        ch: Channel,
        kind: RecipientKind,
        user_id: &str,
        title: &str,
        body: &str,
        campaign_id: Option<String>,
        notification_id: Option<String>,
        now: u64,
    ) -> Result<(), ApiError> {
        let delivery_id = new_delivery_id();
        if let Some(sender) = self.unconfigured_sender(ch) {
            let reason = sender
                .reason
                .unwrap_or_else(|| format!("{} channel is not configured", sender.driver));
            self.campaigns
                .save_delivery(DeliveryRecord {
                    id: delivery_id,
                    campaign_id,
                    notification_id,
                    user_id: user_id.into(),
                    recipient_kind: kind.as_str().into(),
                    channel: channel_name(ch).into(),
                    address: None,
                    status: "failed".into(),
                    error: Some(reason),
                    attempts: 1,
                    updated_at_unix: now,
                    title: Some(title.to_string()),
                    body: Some(body.to_string()),
                    payload_json: None,
                    provider: None,
                    provider_message_id: None,
                    error_class: Some("disabled".into()),
                    next_attempt_at: None,
                    lease_until: None,
                })
                .await
                .map_err(ApiError::Internal)?;
            return Ok(());
        }

        let address = self.resolve_address(ch, kind, user_id).await?;
        let Some(address) = address else {
            self.campaigns
                .save_delivery(DeliveryRecord {
                    id: delivery_id,
                    campaign_id,
                    notification_id,
                    user_id: user_id.into(),
                    recipient_kind: kind.as_str().into(),
                    channel: channel_name(ch).into(),
                    address: None,
                    status: "failed".into(),
                    error: Some(format!(
                        "missing {} for user {user_id}",
                        match ch {
                            Channel::Email => "email",
                            Channel::Sms => "phone",
                            Channel::InApp => "address",
                        }
                    )),
                    attempts: 1,
                    updated_at_unix: now,
                    title: Some(title.to_string()),
                    body: Some(body.to_string()),
                    payload_json: None,
                    provider: None,
                    provider_message_id: None,
                    error_class: Some("permanent".into()),
                    next_attempt_at: None,
                    lease_until: None,
                })
                .await
                .map_err(ApiError::Internal)?;
            return Ok(());
        };

        if self
            .suppressions
            .is_suppressed(channel_name(ch), &address)
            .await
            .map_err(ApiError::Internal)?
        {
            self.campaigns
                .save_delivery(DeliveryRecord {
                    id: delivery_id,
                    campaign_id,
                    notification_id,
                    user_id: user_id.into(),
                    recipient_kind: kind.as_str().into(),
                    channel: channel_name(ch).into(),
                    address: Some(address),
                    status: "skipped".into(),
                    error: Some("suppressed".into()),
                    attempts: 0,
                    updated_at_unix: now,
                    title: Some(title.to_string()),
                    body: Some(body.to_string()),
                    payload_json: None,
                    provider: None,
                    provider_message_id: None,
                    error_class: None,
                    next_attempt_at: None,
                    lease_until: None,
                })
                .await
                .map_err(ApiError::Internal)?;
            return Ok(());
        }

        self.campaigns
            .save_delivery(DeliveryRecord {
                id: delivery_id.clone(),
                campaign_id,
                notification_id,
                user_id: user_id.into(),
                recipient_kind: kind.as_str().into(),
                channel: channel_name(ch).into(),
                address: Some(address.clone()),
                status: "pending".into(),
                error: None,
                attempts: 0,
                updated_at_unix: now,
                title: Some(title.to_string()),
                body: Some(body.to_string()),
                payload_json: None,
                provider: None,
                provider_message_id: None,
                error_class: None,
                next_attempt_at: None,
                lease_until: None,
            })
            .await
            .map_err(ApiError::Internal)?;

        if let Some(queue) = &self.queue {
            let envelope = JobEnvelope::new(
                "messaging.deliver",
                json!({
                    "delivery_id": delivery_id,
                    "title": title,
                    "body": body,
                }),
            );
            queue
                .enqueue(envelope)
                .await
                .map_err(|e| ApiError::Internal(e.to_string()))?;
            return Ok(());
        }

        let result = self
            .deliver_message(
                ch,
                &address,
                title,
                body,
                None,
                None,
                MessageIntent::Transactional,
            )
            .await
            .map(|_| ());
        match result {
            Ok(()) => {
                self.campaigns
                    .update_delivery_status(&delivery_id, "sent", None, 1, unix_now())
                    .await
                    .map_err(ApiError::Internal)?;
            }
            Err(e) => {
                self.campaigns
                    .update_delivery_status(
                        &delivery_id,
                        "failed",
                        Some(e.to_string()),
                        1,
                        unix_now(),
                    )
                    .await
                    .map_err(ApiError::Internal)?;
            }
        }
        Ok(())
    }

    /// Publish-time email gate: the UI is not the authority.
    async fn validate_campaign_email(
        &self,
        channels: &[Channel],
        intent: MessageIntent,
    ) -> Result<(), ApiError> {
        if !channels.contains(&Channel::Email) {
            return Ok(());
        }
        let caps = self.channel_capabilities().await?;
        let available = if intent.is_marketing() {
            caps.email.supports_marketing
        } else {
            caps.email.supports_transactional
        };
        if available {
            return Ok(());
        }
        Err(ApiError::Invalid(
            caps.email
                .reason
                .unwrap_or_else(|| "email channel is not available for this intent".into()),
        ))
    }

    fn unconfigured_sender(&self, ch: Channel) -> Option<SenderInfo> {
        let sender = match ch {
            Channel::InApp => return None,
            Channel::Email => self.email.sender(),
            Channel::Sms => self.sms.sender(),
        };
        (!sender.configured).then_some(sender)
    }

    /// One channel attempt with a typed outcome. Campaign SMS stays closed until
    /// the business template mapping exists (Task 15 wires it).
    async fn deliver_message(
        &self,
        ch: Channel,
        address: &str,
        title: &str,
        body: &str,
        html: Option<&str>,
        unsubscribe_url: Option<&str>,
        intent: MessageIntent,
    ) -> Result<forge_module_messaging_api::DeliveryReceipt, SendError> {
        match ch {
            Channel::InApp => Ok(forge_module_messaging_api::DeliveryReceipt::accepted(None)),
            Channel::Email => {
                let list_unsubscribe = if intent.is_marketing() {
                    unsubscribe_url.map(|url| ListUnsubscribe {
                        url: url.to_string(),
                        one_click: true,
                    })
                } else {
                    None
                };
                let message = EmailMessage {
                    to: address.to_string(),
                    subject: title.to_string(),
                    text: body.to_string(),
                    html: html.map(str::to_string),
                    reply_to: None,
                    list_unsubscribe,
                    auto_submitted: false,
                    message_id: None,
                };
                self.email.send(&message).await
            }
            Channel::Sms => Err(SendError::new(
                SendErrorClass::Permanent,
                "SMS campaign requires a provider template mapping",
            )),
        }
    }

    async fn deliver_sms_from_payload(
        &self,
        address: &str,
        payload: &serde_json::Value,
    ) -> Result<forge_module_messaging_api::DeliveryReceipt, SendError> {
        let sms = payload.get("sms").ok_or_else(|| {
            SendError::new(
                SendErrorClass::Permanent,
                "SMS delivery payload missing sms mapping",
            )
        })?;
        let template_code = sms
            .get("template_code")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        if template_code.is_empty() {
            return Err(SendError::new(
                SendErrorClass::Permanent,
                "SMS delivery payload missing template_code",
            ));
        }
        let params = if let Some(pairs) = sms.get("param_pairs").and_then(|v| v.as_array()) {
            pairs
                .iter()
                .filter_map(|pair| {
                    let arr = pair.as_array()?;
                    Some((
                        arr.first()?.as_str()?.to_string(),
                        arr.get(1)?.as_str().unwrap_or_default().to_string(),
                    ))
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let text = payload
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let message = SmsMessage::new(address, template_code, params).with_text(text);
        self.sms.send_message(&message).await
    }

    fn notify_payload_hash(req: &NotifyRequest) -> String {
        payload_hash_json(&json!({
            "user_id": req.user_id,
            "title": req.title,
            "body": req.body,
            "level": req.level,
            "link": req.link,
            "category": req.category,
            "source_module": req.source_module,
            "channels": req.channels,
            "locale": req.locale,
        }))
    }

    fn audience_parts(audience: &Audience) -> (String, serde_json::Value) {
        match audience {
            Audience::All => ("all".into(), json!({})),
            Audience::Users { ids } => ("users".into(), json!({ "ids": ids })),
            Audience::Roles { ids } => ("roles".into(), json!({ "ids": ids })),
            Audience::Depts { ids } => ("depts".into(), json!({ "ids": ids })),
            }
    }

    fn build_record(
        id: String,
        req: &CampaignRequest,
        kind: RecipientKind,
        audience: (String, serde_json::Value),
        status: &str,
        created_by: Option<String>,
        now: u64,
        idempotency_key: Option<String>,
    ) -> CampaignRecord {
        let (audience_kind, audience_json) = audience;
        let channels = if req.channels.is_empty() {
            vec![Channel::InApp]
        } else {
            req.channels.clone()
        };
        CampaignRecord {
            id,
            title: req.title.clone(),
            body: req.body.clone(),
            level: req.level.clone(),
            link: req.link.clone(),
            audience_kind,
            audience_json,
            channels_json: json!(channels
                .iter()
                .map(|c| channel_name(*c))
                .collect::<Vec<_>>()),
            status: status.into(),
            created_by,
            created_at_unix: now,
            sent_at_unix: None,
            recipient_kind: kind.as_str().into(),
            category: req
                .category
                .unwrap_or(MessageCategory::Announce)
                .as_str()
                .into(),
            idempotency_key,
            locale: req.locale.unwrap_or_default().as_str().into(),
            fanout_cursor: None,
            snapshot_frozen: false,
            fanout_attempts: 0,
            fanout_updated_at: None,
            sms_template_key: req.sms_template_key.clone(),
            sms_params_json: json!(req.sms_params),
        }
    }

    fn campaign_payload_hash(req: &CampaignRequest) -> String {
        payload_hash_json(&json!({
            "title": req.title,
            "body": req.body,
            "level": req.level,
            "link": req.link,
            "audience": req.audience,
            "channels": req.channels,
            "category": req.category,
            "locale": req.locale,
            "draft_id": req.draft_id,
            "sms_template_key": req.sms_template_key,
            "sms_params": req.sms_params,
        }))
    }

    fn recipient_notify_payload_hash(req: &RecipientNotifyRequest) -> String {
        payload_hash_json(&json!({
            "kind": req.recipient.kind,
            "recipient": req.recipient.id,
            "title": req.title,
            "body": req.body,
            "level": req.level,
            "link": req.link,
            "category": req.category,
            "source_module": req.source_module,
            "channels": req.channels,
        }))
    }

    fn member_campaign_payload_hash(req: &MemberCampaignRequest) -> String {
        payload_hash_json(&json!({
            "kind": "member",
            "audience": req.audience,
            "title": req.title,
            "body": req.body,
            "level": req.level,
            "link": req.link,
            "channels": req.channels,
            "category": req.category,
            "locale": req.locale,
            "sms_template_key": req.sms_template_key,
            "sms_params": req.sms_params,
        }))
    }

    async fn load_sms_template(
        &self,
        key: &str,
        locale: MessageLocale,
    ) -> Result<forge_module_messaging_api::MessageTemplate, ApiError> {
        if let Some(row) = self
            .template_store
            .get(key, Channel::Sms, locale)
            .await
            .map_err(ApiError::Internal)?
        {
            return Ok(row);
        }
        if locale != MessageLocale::Zh {
            if let Some(row) = self
                .template_store
                .get(key, Channel::Sms, MessageLocale::Zh)
                .await
                .map_err(ApiError::Internal)?
            {
                return Ok(row);
            }
        }
        Err(ApiError::Invalid(format!(
            "SMS template '{key}' not found"
        )))
    }

    async fn validate_campaign_sms(
        &self,
        req: &CampaignRequest,
        channels: &[Channel],
        intent: MessageIntent,
    ) -> Result<(), ApiError> {
        if !channels.contains(&Channel::Sms) {
            return Ok(());
        }
        let key = req
            .sms_template_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ApiError::Invalid("SMS channel requires sms_template_key".into()))?;
        let locale = req.locale.unwrap_or_default();
        let template = self.load_sms_template(key, locale).await?;
        require_sms_mapping(&template, intent)?;
        if !self.sms.sender().configured {
            return Err(ApiError::Invalid(
                self.sms
                    .sender()
                    .reason
                    .unwrap_or_else(|| "SMS is not configured".into()),
            ));
        }
        Ok(())
    }

    /// Resolve the targets of an already-stored campaign inside its own identity
    /// space. Operator campaigns re-derive the audience from the record; member
    /// campaigns use the persisted member audience and the host resolver.
    async fn resolve_record_targets(
        &self,
        camp: &CampaignRecord,
        kind: RecipientKind,
    ) -> Result<Vec<String>, ApiError> {
        match kind {
            RecipientKind::Operator => {
                let audience = Self::audience_from_record(camp)?;
                self.audience.resolve_user_ids(&audience).await
            }
            RecipientKind::Member => {
                let audience = Self::member_audience_from_record(camp)?;
                self.resolve_member_ids(&audience).await
            }
        }
    }

    /// Bind the C-end audience resolver. Without it member campaigns are refused
    /// (503) instead of silently targeting the operator identity space.
    pub fn with_member_audience(mut self, resolver: Arc<dyn MemberAudienceResolver>) -> Self {
        self.member_audience = Some(resolver);
        self
    }

    fn member_audience_parts(audience: &MemberAudience) -> (String, serde_json::Value) {
        match audience {
            MemberAudience::All => ("member_all".into(), json!({})),
            MemberAudience::Members { ids } => ("member_ids".into(), json!({ "ids": ids })),
        }
    }

    fn member_audience_from_record(camp: &CampaignRecord) -> Result<MemberAudience, ApiError> {
        let ids: Vec<String> = camp
            .audience_json
            .get("ids")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        match camp.audience_kind.as_str() {
            "member_all" => Ok(MemberAudience::All),
            "member_ids" => Ok(MemberAudience::Members { ids }),
            other => Err(ApiError::Internal(format!(
                "campaign {} is not a member audience ({other})",
                camp.id
            ))),
        }
    }

    async fn resolve_member_ids(
        &self,
        audience: &MemberAudience,
    ) -> Result<Vec<String>, ApiError> {
        let resolver = self.member_audience.as_ref().ok_or_else(|| {
            ApiError::Unavailable("member audience resolver is not configured for this host".into())
        })?;
        resolver.resolve_member_ids(audience).await
    }

    fn audience_from_record(camp: &CampaignRecord) -> Result<Audience, ApiError> {
        let ids = |key: &str| -> Vec<String> {
            camp.audience_json
                .get(key)
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        match camp.audience_kind.as_str() {
            "all" => Ok(Audience::All),
            "users" => Ok(Audience::Users { ids: ids("ids") }),
            "roles" => Ok(Audience::Roles { ids: ids("ids") }),
            "depts" => Ok(Audience::Depts { ids: ids("ids") }),
            other => Err(ApiError::Internal(format!(
                "unknown audience_kind {other}"
            ))),
        }
    }

    fn channels_from_record(camp: &CampaignRecord) -> Vec<Channel> {
        camp.channels_json
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| match v.as_str()? {
                "in_app" => Some(Channel::InApp),
                "email" => Some(Channel::Email),
                "sms" => Some(Channel::Sms),
                _ => None,
            })
            .collect()
    }

    async fn enqueue_fanout(&self, campaign_id: &str, cursor: Option<&str>) -> Result<(), ApiError> {
        self.enqueue_fanout_for_job(campaign_id)
            .await
            .map_err(ApiError::Internal)?;
        let _ = cursor;
        Ok(())
    }

    /// Re-enqueue the next fan-out tick (used by [`crate::jobs::FanoutJob`]).
    pub async fn enqueue_fanout_for_job(&self, campaign_id: &str) -> Result<(), String> {
        let Some(queue) = &self.queue else {
            return Ok(());
        };
        let camp = self
            .campaigns
            .get_campaign(campaign_id)
            .await?
            .ok_or_else(|| format!("campaign {campaign_id} missing"))?;
        let cursor = camp.fanout_cursor.clone().unwrap_or_default();
        let mut envelope = JobEnvelope::new(
            crate::jobs::JOB_FANOUT,
            json!({ "campaign_id": campaign_id }),
        );
        envelope.unique_key = Some(if cursor.is_empty() {
            format!("fanout:{campaign_id}")
        } else {
            format!("fanout:{campaign_id}:after:{cursor}")
        });
        queue
            .enqueue(envelope)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// One fan-out tick: freeze snapshot if needed, process one keyset page.
    /// Returns `true` when more work remains (caller should re-enqueue).
    pub async fn process_fanout_tick(&self, campaign_id: &str) -> Result<bool, ApiError> {
        let mut camp = self
            .campaigns
            .get_campaign(campaign_id)
            .await
            .map_err(ApiError::Internal)?
            .ok_or(ApiError::NotFound)?;
        if camp.status == "cancelled" || camp.status == "sent" || camp.status == "failed" {
            return Ok(false);
        }

        let now = unix_now();
        let kind = RecipientKind::parse(&camp.recipient_kind);
        if !camp.snapshot_frozen {
            let mut user_ids = self.resolve_record_targets(&camp, kind).await?;
            user_ids.sort();
            user_ids.dedup();
            if user_ids.is_empty() {
                camp.status = "failed".into();
                self.campaigns
                    .save_campaign(camp)
                    .await
                    .map_err(ApiError::Internal)?;
                return Err(ApiError::Invalid("audience resolved to zero users".into()));
            }
            if user_ids.len() > MAX_SNAPSHOT_RECIPIENTS {
                camp.status = "failed".into();
                self.campaigns
                    .save_campaign(camp)
                    .await
                    .map_err(ApiError::Internal)?;
                return Err(ApiError::Invalid(format!(
                    "audience exceeds {MAX_SNAPSHOT_RECIPIENTS} recipients"
                )));
            }
            self.snapshot
                .insert_many(campaign_id, kind, &user_ids)
                .await
                .map_err(ApiError::Internal)?;
            camp.snapshot_frozen = true;
            camp.status = "sending".into();
            camp.fanout_updated_at = Some(now);
            self.campaigns
                .save_campaign(camp.clone())
                .await
                .map_err(ApiError::Internal)?;
        }

        let cursor = camp.fanout_cursor.clone().unwrap_or_default();
        let page = self
            .snapshot
            .page_after(campaign_id, kind, &cursor, FANOUT_PAGE_SIZE)
            .await
            .map_err(ApiError::Internal)?;
        if page.is_empty() {
            if camp.status != "cancelled" {
                camp.status = "sent".into();
                camp.sent_at_unix = Some(now);
                camp.fanout_updated_at = Some(now);
                self.campaigns
                    .save_campaign(camp)
                    .await
                    .map_err(ApiError::Internal)?;
            }
            return Ok(false);
        }

        let channels = Self::channels_from_record(&camp);
        let channels = if channels.is_empty() {
            vec![Channel::InApp]
        } else {
            channels
        };

        for user_id in &page {
            let current = self
                .campaigns
                .get_campaign(campaign_id)
                .await
                .map_err(ApiError::Internal)?;
            if current
                .as_ref()
                .map(|c| c.status == "cancelled")
                .unwrap_or(true)
            {
                return Ok(false);
            }

            let mut note_id = None;
            let camp_category = MessageCategory::parse(&camp.category);
            let camp_kind = RecipientKind::parse(&camp.recipient_kind);
            if channels.contains(&Channel::InApp) {
                let skip_in_app = if let Some(policy) = &self.policy {
                    matches!(
                        policy
                            .policy_check(
                                Channel::InApp,
                                camp_kind,
                                user_id,
                                "",
                                camp_category,
                                camp_category.intent(),
                                now,
                            )
                            .await
                            .map_err(ApiError::Internal)?,
                        Decision::Skip(_)
                    )
                } else {
                    false
                };
                if !skip_in_app {
                    let row = InboxRecord {
                        id: deterministic_inbox_id(camp_kind, campaign_id, user_id),
                        user_id: user_id.clone(),
                        recipient_kind: camp.recipient_kind.clone(),
                        title: camp.title.clone(),
                        body: camp.body.clone(),
                        level: camp.level.clone(),
                        link: camp.link.clone(),
                        category: camp.category.clone(),
                        campaign_id: Some(campaign_id.to_string()),
                        source_module: Some(crate::MODULE_ID.into()),
                        read_at_unix: None,
                        created_at_unix: now,
                        seq: 0,
                    };
                    let inserted_seq = self
                        .inbox
                        .create_if_absent(row.clone())
                        .await
                        .map_err(ApiError::Internal)?;
                    note_id = Some(row.id.clone());
                    if let Some(seq) = inserted_seq {
                        self.hub.publish_notification(
                            user_id,
                            json!({
                                "id": row.id,
                                "title": row.title,
                                "level": row.level,
                                "campaign_id": campaign_id,
                                "unread_hint": true,
                                "seq": seq,
                            }),
                        );
                    }
                }
            }

            for ch in channels.iter().copied().filter(|c| *c != Channel::InApp) {
                let address = self.resolve_address(ch, camp_kind, user_id).await?;
                let channel = channel_name(ch);
                let delivery_id = deterministic_delivery_id(camp_kind, campaign_id, user_id, channel);
                let intent = MessageCategory::parse(&camp.category).intent();
                let unsubscribe_url = if intent.is_marketing() {
                    self.policy.as_ref().and_then(|p| {
                        p.signer
                            .as_ref()
                            .map(|s| s.unsubscribe_url(user_id, ch))
                    })
                } else {
                    None
                };
                let (title, _rendered_body, payload) = if ch == Channel::Email {
                    let rendered = campaign_email_payload_async(
                        &camp,
                        self.templates.as_ref(),
                        unsubscribe_url.as_deref(),
                    )
                    .await?;
                    let payload = rendered_email_json(
                        &rendered,
                        address.as_deref(),
                        unsubscribe_url.as_deref(),
                    );
                    (
                        rendered.subject.clone().unwrap_or_else(|| camp.title.clone()),
                        rendered.text.clone(),
                        payload,
                    )
                } else if ch == Channel::Sms {
                    let key = camp.sms_template_key.as_deref().ok_or_else(|| {
                        ApiError::Invalid("SMS campaign missing sms_template_key".into())
                    })?;
                    let locale = MessageLocale::parse(&camp.locale).unwrap_or_default();
                    let template = self.load_sms_template(key, locale).await?;
                    let mapping = require_sms_mapping(&template, intent)?;
                    let sms_params: BTreeMap<String, String> = camp
                        .sms_params_json
                        .as_object()
                        .map(|obj| {
                            obj.iter()
                                .filter_map(|(k, v)| {
                                    v.as_str().map(|s| (k.clone(), s.to_string()))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let mut vars = BTreeMap::new();
                    for key in &template.variables {
                        if let Some(value) = sms_params.get(key) {
                            vars.insert(key.clone(), value.clone());
                        } else if key == "body" {
                            vars.insert(key.clone(), camp.body.clone());
                        } else if key == "title" {
                            vars.insert(key.clone(), camp.title.clone());
                        } else if key == "unsubscribe_url" {
                            if let Some(url) = unsubscribe_url.as_deref() {
                                vars.insert(key.clone(), url.to_string());
                            }
                        }
                    }
                    let rendered = crate::render::render_template(&template, &vars)?;
                    let params = sms_delivery_params(
                        &mapping,
                        &sms_params,
                        unsubscribe_url.as_deref(),
                    );
                    let payload = rendered_sms_json(
                        &mapping,
                        &params,
                        &rendered.text,
                        address.as_deref(),
                    );
                    (camp.title.clone(), rendered.text, payload)
                } else {
                    (
                        camp.title.clone(),
                        camp.body.clone(),
                        json!({
                            "title": camp.title,
                            "body": camp.body,
                            "channel": channel,
                            "address": address,
                            "unsubscribe_url": unsubscribe_url,
                        }),
                    )
                };
                let inserted = self
                    .campaigns
                    .insert_delivery_if_absent(DeliveryRecord {
                        id: delivery_id.clone(),
                        campaign_id: Some(campaign_id.to_string()),
                        notification_id: note_id.clone(),
                        user_id: user_id.clone(),
                        recipient_kind: camp.recipient_kind.clone(),
                        channel: channel.into(),
                        address: address.clone(),
                        status: "pending".into(),
                        error: None,
                        attempts: 0,
                        updated_at_unix: now,
                        title: Some(title.clone()),
                        body: Some(camp.body.clone()),
                        payload_json: Some(payload),
                        provider: None,
                        provider_message_id: None,
                        error_class: None,
                        next_attempt_at: None,
                        lease_until: None,
                    })
                    .await
                    .map_err(ApiError::Internal)?;
                if !inserted {
                    continue;
                }
                if let Some(queue) = &self.queue {
                    let mut envelope = JobEnvelope::new(
                        "messaging.deliver",
                        json!({
                            "delivery_id": delivery_id,
                            "title": title,
                            "body": camp.body.clone(),
                        }),
                    );
                    envelope.unique_key = Some(format!("delivery:{delivery_id}"));
                    queue
                        .enqueue(envelope)
                        .await
                        .map_err(|e| ApiError::Internal(e.to_string()))?;
                } else if address
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                {
                    // Sync fallback when no queue is bound 閳?reuse claim/send path.
                    self.deliver_once(&delivery_id).await?;
                } else {
                    let missing = match ch {
                        Channel::Email => "missing email",
                        Channel::Sms => "missing phone",
                        Channel::InApp => "missing address",
                    };
                    self.campaigns
                        .update_delivery_status(
                            &delivery_id,
                            "failed",
                            Some(missing.into()),
                            1,
                            unix_now(),
                        )
                        .await
                        .map_err(ApiError::Internal)?;
                }
            }
        }

        let new_cursor = page.last().cloned();
        let attempts = camp.fanout_attempts.saturating_add(1);
        self.campaigns
            .save_fanout_progress(campaign_id, new_cursor.clone(), now, attempts)
            .await
            .map_err(ApiError::Internal)?;
        Ok(true)
    }

    /// Drain fan-out synchronously (tests / hosts without a queue).
    pub async fn run_fanout_until_idle(&self, campaign_id: &str) -> Result<(), ApiError> {
        loop {
            if !self.process_fanout_tick(campaign_id).await? {
                break;
            }
            tokio::task::yield_now().await;
        }
        Ok(())
    }

    const DELIVERY_LEASE_SECS: u64 = 120;
    const MAX_DELIVERY_ATTEMPTS: u32 = 5;

    fn backoff_secs(attempts: u32) -> u64 {
        match attempts {
            0 | 1 => 1,
            2 => 2,
            3 => 4,
            4 => 8,
            _ => 16,
        }
    }

    /// Claim 閳?send 閳?finish/defer for one delivery. Duplicate claims are no-ops.
    pub async fn deliver_once(&self, delivery_id: &str) -> Result<(), ApiError> {
        let now = self
            .policy
            .as_ref()
            .map(|p| p.clock())
            .unwrap_or_else(unix_now);
        if !self
            .campaigns
            .claim_delivery(delivery_id, now, Self::DELIVERY_LEASE_SECS)
            .await
            .map_err(ApiError::Internal)?
        {
            return Ok(());
        }

        let row = self
            .campaigns
            .get_delivery(delivery_id)
            .await
            .map_err(ApiError::Internal)?
            .ok_or(ApiError::NotFound)?;
        let attempts = row.attempts.saturating_add(1);
        let channel = match row.channel.as_str() {
            "sms" => Channel::Sms,
            _ => Channel::Email,
        };
        let sender = match channel {
            Channel::Sms => self.sms.sender(),
            _ => self.email.sender(),
        };
        if !sender.configured {
            self.campaigns
                .finish_delivery(
                    delivery_id,
                    "failed",
                    Some("disabled".into()),
                    Some(sender.driver),
                    None,
                    attempts,
                    now,
                )
                .await
                .map_err(ApiError::Internal)?;
            forge_web_axum::record_domain_failure(forge_web_axum::DOMAIN_DELIVERY);
            return Ok(());
        }

        let Some(address) = row.address.as_deref().filter(|s| !s.trim().is_empty()) else {
            self.campaigns
                .finish_delivery(
                    delivery_id,
                    "failed",
                    Some("permanent".into()),
                    None,
                    None,
                    attempts,
                    now,
                )
                .await
                .map_err(ApiError::Internal)?;
            return Ok(());
        };

        if self
            .suppressions
            .is_suppressed(channel_name(channel), address)
            .await
            .map_err(ApiError::Internal)?
        {
            self.campaigns
                .update_delivery_status(
                    delivery_id,
                    "skipped",
                    Some("suppressed".into()),
                    attempts,
                    now,
                )
                .await
                .map_err(ApiError::Internal)?;
            return Ok(());
        }

        let campaign = if let Some(campaign_id) = row.campaign_id.as_deref() {
            self.campaigns
                .get_campaign(campaign_id)
                .await
                .map_err(ApiError::Internal)?
        } else {
            None
        };
        let category = campaign
            .as_ref()
            .map(|c| MessageCategory::parse(&c.category))
            .unwrap_or(MessageCategory::System);
        let intent = category.intent();
        let template_key = row
            .payload_json
            .as_ref()
            .and_then(|v| {
                v.get("sms_template_key")
                    .or_else(|| v.get("template_key"))
                    .and_then(|x| x.as_str())
            })
            .or_else(|| campaign.as_ref().and_then(|c| c.sms_template_key.as_deref()))
            .unwrap_or("");
        let locale = campaign
            .as_ref()
            .map(|c| c.locale.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                row.payload_json
                    .as_ref()
                    .and_then(|v| v.get("locale"))
                    .and_then(|x| x.as_str())
            })
            .unwrap_or("");
        let started = std::time::Instant::now();
        if let Some(policy) = &self.policy {
            match policy
                .policy_check(
                    channel,
                    RecipientKind::parse(&row.recipient_kind),
                    &row.user_id,
                    address,
                    category,
                    intent,
                    now,
                )
                .await
                .map_err(ApiError::Internal)?
            {
                Decision::Skip(_) => {
                    self.campaigns
                        .finish_delivery(
                            delivery_id,
                            "skipped",
                            None,
                            None,
                            None,
                            attempts,
                            now,
                        )
                        .await
                        .map_err(ApiError::Internal)?;
                    return Ok(());
                }
                Decision::Defer(next) => {
                    self.campaigns
                        .defer_delivery(
                            delivery_id,
                            next,
                            Some("quiet_hours".into()),
                            attempts.saturating_sub(1),
                            now,
                        )
                        .await
                        .map_err(ApiError::Internal)?;
                    return Ok(());
                }
                Decision::Deliver => {}
            }
        }

        let title = row
            .title
            .clone()
            .or_else(|| {
                row.payload_json
                    .as_ref()
                    .and_then(|v| v.get("title"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
            .or_else(|| {
                row.payload_json
                    .as_ref()
                    .and_then(|v| v.get("email"))
                    .and_then(|v| v.get("subject"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "Notification".into());
        let body = row
            .body
            .clone()
            .or_else(|| {
                row.payload_json
                    .as_ref()
                    .and_then(|v| v.get("body"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
            .or_else(|| {
                row.payload_json
                    .as_ref()
                    .and_then(|v| v.get("email"))
                    .and_then(|v| v.get("text"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let html = row
            .payload_json
            .as_ref()
            .and_then(|v| v.get("email"))
            .and_then(|v| v.get("html"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let unsubscribe_url = row
            .payload_json
            .as_ref()
            .and_then(|v| {
                v.get("unsubscribe_url")
                    .or_else(|| v.pointer("/email/list_unsubscribe"))
            })
            .and_then(|v| v.as_str())
            .map(str::to_string);

        let send_result = if channel == Channel::Sms {
            match row.payload_json.as_ref() {
                Some(payload) => self.deliver_sms_from_payload(address, payload).await,
                None => Err(SendError::new(
                    SendErrorClass::Permanent,
                    "SMS delivery missing payload",
                )),
            }
        } else {
            self.deliver_message(
                channel,
                address,
                &title,
                &body,
                html.as_deref(),
                unsubscribe_url.as_deref(),
                intent,
            )
            .await
        };

        let duration_ms = started.elapsed().as_millis() as u64;
        let intent_label = match intent {
            MessageIntent::Marketing => "marketing",
            MessageIntent::Transactional => "transactional",
        };
        let provider = sender.driver.as_str();
        match send_result {
            Ok(receipt) => {
                let provider_id = receipt.provider_message_id.clone();
                self.campaigns
                    .finish_delivery(
                        delivery_id,
                        "sent",
                        None,
                        Some(sender.driver.clone()),
                        receipt.provider_message_id,
                        attempts,
                        unix_now(),
                    )
                    .await
                    .map_err(ApiError::Internal)?;
                tracing::info!(
                    channel = %channel_name(channel),
                    provider,
                    intent = intent_label,
                    outcome = "sent",
                    error_class = "",
                    template_key,
                    locale,
                    duration_ms,
                    provider_id = provider_id.as_deref().unwrap_or(""),
                    "messaging deliver"
                );
                Ok(())
            }
            Err(e) => {
                let class = e.class.as_str();
                let outcome = match e.class {
                    SendErrorClass::Permanent | SendErrorClass::Disabled => {
                        self.campaigns
                            .finish_delivery(
                                delivery_id,
                                "failed",
                                Some(class.into()),
                                Some(sender.driver.clone()),
                                None,
                                attempts,
                                unix_now(),
                            )
                            .await
                            .map_err(ApiError::Internal)?;
                        "failed"
                    }
                    SendErrorClass::UnknownOutcome => {
                        self.campaigns
                            .finish_delivery(
                                delivery_id,
                                "uncertain",
                                Some(class.into()),
                                Some(sender.driver.clone()),
                                None,
                                attempts,
                                unix_now(),
                            )
                            .await
                            .map_err(ApiError::Internal)?;
                        "uncertain"
                    }
                    SendErrorClass::Transient | SendErrorClass::RateLimited => {
                        if attempts >= Self::MAX_DELIVERY_ATTEMPTS {
                            self.campaigns
                                .finish_delivery(
                                    delivery_id,
                                    "failed",
                                    Some(class.into()),
                                    Some(sender.driver.clone()),
                                    None,
                                    attempts,
                                    unix_now(),
                                )
                                .await
                                .map_err(ApiError::Internal)?;
                            "failed"
                        } else {
                            let delay = e
                                .retry_after
                                .map(|d| d.as_secs())
                                .unwrap_or_else(|| Self::backoff_secs(attempts));
                            self.campaigns
                                .defer_delivery(
                                    delivery_id,
                                    unix_now().saturating_add(delay),
                                    Some(class.into()),
                                    attempts,
                                    unix_now(),
                                )
                                .await
                                .map_err(ApiError::Internal)?;
                            "deferred"
                        }
                    }
                };
                tracing::warn!(
                    channel = %channel_name(channel),
                    provider,
                    intent = intent_label,
                    outcome,
                    error_class = class,
                    template_key,
                    locale,
                    duration_ms,
                    "messaging deliver"
                );
                forge_web_axum::record_domain_failure(forge_web_axum::DOMAIN_DELIVERY);
                Ok(())
            }
        }
    }

    /// Redispatch sweeper: due pending, expired leases, stalled fan-outs.
    pub async fn redispatch_once(&self) -> Result<serde_json::Value, ApiError> {
        let now = unix_now();
        let expired = self
            .campaigns
            .reset_expired_leases(now)
            .await
            .map_err(ApiError::Internal)?;
        let due = self
            .campaigns
            .list_due_pending(now, 100)
            .await
            .map_err(ApiError::Internal)?;
        let mut enqueued = 0u64;
        if let Some(queue) = &self.queue {
            for row in &due {
                let mut envelope = JobEnvelope::new(
                    crate::jobs::JOB_DELIVER,
                    json!({
                        "delivery_id": row.id,
                        "title": row.title,
                        "body": row.body,
                    }),
                );
                envelope.unique_key = Some(format!("delivery:{}", row.id));
                queue
                    .enqueue(envelope)
                    .await
                    .map_err(|e| ApiError::Internal(e.to_string()))?;
                enqueued += 1;
            }
        } else {
            for row in &due {
                self.deliver_once(&row.id).await?;
                enqueued += 1;
            }
        }

        let stalled = self
            .campaigns
            .list_stalled_campaigns(now, 120)
            .await
            .map_err(ApiError::Internal)?;
        let mut fanouts = 0u64;
        for camp in stalled {
            if camp.fanout_attempts >= 20 {
                let mut failed = camp.clone();
                failed.status = "failed".into();
                self.campaigns
                    .save_campaign(failed)
                    .await
                    .map_err(ApiError::Internal)?;
                continue;
            }
            self.enqueue_fanout_for_job(&camp.id)
                .await
                .map_err(ApiError::Internal)?;
            fanouts += 1;
        }

        Ok(json!({
            "expired_leases": expired,
            "enqueued_deliveries": enqueued,
            "stalled_fanouts": fanouts,
        }))
    }

    #[allow(dead_code)]
    async fn fan_out(
        &self,
        campaign_id: &str,
        req: &CampaignRequest,
        channels: &[Channel],
        user_ids: &[String],
        now: u64,
    ) -> Result<(), ApiError> {
        // Legacy sync path used when no job queue is bound.
        for chunk in user_ids.chunks(FANOUT_CHUNK_SIZE) {
            let current = self
                .campaigns
                .get_campaign(campaign_id)
                .await
                .map_err(ApiError::Internal)?;
            if current
                .as_ref()
                .map(|c| c.status == "cancelled")
                .unwrap_or(true)
            {
                return Ok(());
            }

            for user_id in chunk {
                let mut note_id = None;
                if channels.contains(&Channel::InApp) {
                    let row = InboxRecord {
                        id: deterministic_inbox_id(RecipientKind::Operator, campaign_id, user_id),
                        user_id: user_id.clone(),
                        recipient_kind: "operator".into(),
                        title: req.title.clone(),
                        body: req.body.clone(),
                        level: req.level.clone(),
                        link: req.link.clone(),
                        category: req
                        .category
                        .unwrap_or(MessageCategory::Announce)
                        .as_str()
                            .into(),
                        campaign_id: Some(campaign_id.to_string()),
                        source_module: Some(crate::MODULE_ID.into()),
                        read_at_unix: None,
                        created_at_unix: now,
                        seq: 0,
                    };
                    let inserted_seq = self
                        .inbox
                        .create_if_absent(row.clone())
                        .await
                        .map_err(ApiError::Internal)?;
                    note_id = Some(row.id.clone());
                    if let Some(seq) = inserted_seq {
                    self.hub.publish_notification(
                        user_id,
                        json!({
                            "id": row.id,
                            "title": row.title,
                            "level": row.level,
                            "campaign_id": campaign_id,
                            "unread_hint": true,
                            "seq": seq,
                        }),
                    );
                    }
                }
                for ch in channels.iter().copied().filter(|c| *c != Channel::InApp) {
                    self.deliver_channel(
                        ch,
                        RecipientKind::Operator,
                        user_id,
                        &req.title,
                        &req.body,
                        Some(campaign_id.to_string()),
                        note_id.clone(),
                        now,
                    )
                    .await?;
                }
            }
            tokio::task::yield_now().await;
        }
        Ok(())
    }
}

fn channel_name(ch: Channel) -> &'static str {
    match ch {
        Channel::InApp => "in_app",
        Channel::Email => "email",
        Channel::Sms => "sms",
    }
}

impl MessagePublisher for MessagingService {
    fn notify_user<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        key: &'a IdempotencyKey,
        req: NotifyRequest,
    ) -> MsgFuture<'a, String> {
        // Operator notifications are the historical case; both entry points share
        // one implementation so the identity kind cannot be forgotten on one of them.
        let hash = Self::notify_payload_hash(&req);
        let converted = RecipientNotifyRequest {
            recipient: Recipient::operator(&req.user_id),
            title: req.title,
            body: req.body,
            level: req.level,
            link: req.link,
            category: req.category,
            source_module: req.source_module,
            channels: req.channels,
        };
        Box::pin(async move { self.notify_recipient_with_hash(ctx, key, converted, hash).await })
    }

    fn notify_recipient<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        key: &'a IdempotencyKey,
        req: RecipientNotifyRequest,
    ) -> MsgFuture<'a, String> {
        let hash = Self::recipient_notify_payload_hash(&req);
        Box::pin(async move { self.notify_recipient_with_hash(ctx, key, req, hash).await })
    }

    fn publish_campaign<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        key: &'a IdempotencyKey,
        req: CampaignRequest,
    ) -> MsgFuture<'a, String> {
        Box::pin(async move {
            if let Some(link) = req.link.as_deref() {
                validate_in_app_link(link).map_err(ApiError::Invalid)?;
            }

            let hash = Self::campaign_payload_hash(&req);
            match self
                .idempotency
                .claim(SCOPE_CAMPAIGN, key.as_str(), &hash)
                .await
                .map_err(ApiError::Internal)?
            {
                ClaimOutcome::Replay { subject_id } => {
                    // Legacy backfill (`payload_hash=''`) skips comparison.
                    return Ok(subject_id);
                }
                ClaimOutcome::InProgress => {
                    return Err(ApiError::Conflict(
                        "Idempotency-Key claim already in progress".into(),
                    ));
                }
                ClaimOutcome::Conflict => {
                return Err(ApiError::Conflict(
                    "Idempotency-Key already used with a different payload".into(),
                ));
                }
                ClaimOutcome::New => {}
            }

            let async_path = self.queue.is_some();
            let mut committed = false;
            let result = async {
            let channels = if req.channels.is_empty() {
                vec![Channel::InApp]
            } else {
                req.channels.clone()
            };
                let intent = req
                    .category
                    .unwrap_or(MessageCategory::Announce)
                    .intent();
                self.validate_campaign_sms(&req, &channels, intent).await?;
                self.validate_campaign_email(&channels, intent).await?;
                if let Some(policy) = &self.policy {
                    policy
                        .require_signer_for_marketing(&channels, intent)
                        .map_err(ApiError::Invalid)?;
                    let now = policy.clock();
                    if intent.is_marketing()
                        && channels.contains(&Channel::Sms)
                        && !crate::unsubscribe::marketing_sms_window_open(now)
                    {
                        return Err(ApiError::Invalid(
                            "marketing SMS is only allowed 08:00閳?1:00 Asia/Shanghai".into(),
                        ));
                    }
                }

                // Sync path still resolves up-front so empty audiences fail closed
                // before a durable campaign row is created.
                let user_ids = if async_path {
                    Vec::new()
                } else {
                    let ids = self.audience.resolve_user_ids(&req.audience).await?;
                    if ids.is_empty() {
                return Err(ApiError::Invalid("audience resolved to zero users".into()));
            }
                    ids
                };

            let now = unix_now();
            let created_by = ctx.identity.user_id.clone();
                let initial_status = if async_path { "queued" } else { "sending" };
            let campaign_id = if let Some(draft_id) = req.draft_id.as_deref() {
                let mut draft = self
                    .campaigns
                    .get_campaign(draft_id)
                    .await
                    .map_err(ApiError::Internal)?
                    .ok_or(ApiError::NotFound)?;
                if draft.status != "draft" {
                    return Err(ApiError::Conflict(format!(
                        "campaign {} is {} (expected draft)",
                        draft_id, draft.status
                    )));
                }
                draft.title = req.title.clone();
                draft.body = req.body.clone();
                draft.level = req.level.clone();
                draft.link = req.link.clone();
                let (kind, aj) = Self::audience_parts(&req.audience);
                draft.audience_kind = kind;
                draft.audience_json = aj;
                draft.channels_json = json!(channels
                    .iter()
                    .map(|c| channel_name(*c))
                    .collect::<Vec<_>>());
                draft.category = req
                    .category
                    .unwrap_or(MessageCategory::Announce)
                    .as_str()
                    .into();
                    draft.status = initial_status.into();
                draft.idempotency_key = Some(key.as_str().to_string());
                    draft.locale = req.locale.unwrap_or_default().as_str().into();
                    draft.sms_template_key = req.sms_template_key.clone();
                    draft.sms_params_json = json!(req.sms_params);
                let id = draft.id.clone();
                self.campaigns
                    .save_campaign(draft)
                    .await
                    .map_err(ApiError::Internal)?;
                id
            } else {
                let id = new_campaign_id();
                let row = Self::build_record(
                    id.clone(),
                    &req,
                    RecipientKind::Operator,
                    Self::audience_parts(&req.audience),
                        initial_status,
                    created_by,
                    now,
                    Some(key.as_str().to_string()),
                );
                self.campaigns
                    .save_campaign(row)
                    .await
                    .map_err(ApiError::Internal)?;
                id
            };

                // Commit before any side effect: the campaign row is durable, so a
                // retry must replay this id instead of creating a second campaign.
                self.idempotency
                    .commit(SCOPE_CAMPAIGN, key.as_str(), &campaign_id)
                    .await
                    .map_err(ApiError::Internal)?;
                committed = true;

                if async_path {
                    self.enqueue_fanout(&campaign_id, None).await?;
                } else {
                    // Sync hosts use the same snapshot/payload path as async fan-out
                    // so SMS mapping and per-recipient opt-out links stay consistent.
                    let _ = user_ids;
                    self.run_fanout_until_idle(&campaign_id).await?;
                }
            Ok(campaign_id)
            }
            .await;

            if result.is_err() && !committed {
                let _ = self
                    .idempotency
                    .release(SCOPE_CAMPAIGN, key.as_str())
                    .await;
            }
            result
        })
    }

    fn preview_member_campaign<'a>(
        &'a self,
        _ctx: &'a ModuleContext,
        req: &'a MemberCampaignRequest,
    ) -> MsgFuture<'a, CampaignPreview> {
        Box::pin(async move {
            if let Some(link) = req.link.as_deref() {
                validate_in_app_link(link).map_err(ApiError::Invalid)?;
            }
            let ids = self.resolve_member_ids(&req.audience).await?;
            let sample = ids.iter().take(PREVIEW_SAMPLE).cloned().collect();
            Ok(CampaignPreview {
                count: ids.len() as u64,
                sample,
            })
        })
    }

    fn publish_member_campaign<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        key: &'a IdempotencyKey,
        req: MemberCampaignRequest,
    ) -> MsgFuture<'a, String> {
        Box::pin(async move {
            if let Some(link) = req.link.as_deref() {
                validate_in_app_link(link).map_err(ApiError::Invalid)?;
            }
            let channels = if req.channels.is_empty() {
                vec![Channel::InApp]
            } else {
                req.channels.clone()
            };
            let intent = req.category.unwrap_or(MessageCategory::Announce).intent();
            // Operator-shaped view so the existing channel / template guards apply
            // unchanged; the audience comes from the member resolver instead.
            let view = CampaignRequest {
                title: req.title.clone(),
                body: req.body.clone(),
                level: req.level.clone(),
                link: req.link.clone(),
                category: req.category,
                audience: Audience::All,
                channels: channels.clone(),
                draft_id: None,
                locale: req.locale,
                sms_template_key: req.sms_template_key.clone(),
                sms_params: req.sms_params.clone(),
            };
            self.validate_campaign_sms(&view, &channels, intent).await?;
            self.validate_campaign_email(&channels, intent).await?;
            if let Some(policy) = &self.policy {
                policy
                    .require_signer_for_marketing(&channels, intent)
                    .map_err(ApiError::Invalid)?;
            }

            // Resolve before claiming: an unconfigured/empty member audience is a
            // capability gap, not a consumed idempotency key.
            let ids = self.resolve_member_ids(&req.audience).await?;
            if ids.is_empty() {
                return Err(ApiError::Invalid(
                    "audience resolved to zero members".into(),
                ));
            }

            let hash = Self::member_campaign_payload_hash(&req);
            match self
                .idempotency
                .claim(SCOPE_CAMPAIGN, key.as_str(), &hash)
                .await
                .map_err(ApiError::Internal)?
            {
                ClaimOutcome::Replay { subject_id } => return Ok(subject_id),
                ClaimOutcome::InProgress => {
                    return Err(ApiError::Conflict(
                        "Idempotency-Key claim already in progress".into(),
                    ));
                }
                ClaimOutcome::Conflict => {
                    return Err(ApiError::Conflict(
                        "Idempotency-Key already used with a different payload".into(),
                    ));
                }
                ClaimOutcome::New => {}
            }

            let now = unix_now();
            let id = new_campaign_id();
            let row = Self::build_record(
                id.clone(),
                &view,
                RecipientKind::Member,
                Self::member_audience_parts(&req.audience),
                "queued",
                ctx.identity.user_id.clone(),
                now,
                Some(key.as_str().to_string()),
            );
            let result = async {
                self.campaigns
                    .save_campaign(row)
                    .await
                    .map_err(ApiError::Internal)?;
                self.run_fanout_until_idle(&id).await?;
                self.idempotency
                    .commit(SCOPE_CAMPAIGN, key.as_str(), &id)
                    .await
                    .map_err(ApiError::Internal)?;
                Ok(id.clone())
            }
            .await;
            if result.is_err() {
                let _ = self.idempotency.release(SCOPE_CAMPAIGN, key.as_str()).await;
            }
            result
        })
    }

    fn preview_campaign<'a>(
        &'a self,
        _ctx: &'a ModuleContext,
        req: &'a CampaignRequest,
    ) -> MsgFuture<'a, CampaignPreview> {
        Box::pin(async move {
            if let Some(link) = req.link.as_deref() {
                validate_in_app_link(link).map_err(ApiError::Invalid)?;
            }
            let user_ids = self.audience.resolve_user_ids(&req.audience).await?;
            let sample = user_ids.iter().take(PREVIEW_SAMPLE).cloned().collect();
            Ok(CampaignPreview {
                count: user_ids.len() as u64,
                sample,
            })
        })
    }

    fn save_draft<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        req: CampaignRequest,
    ) -> MsgFuture<'a, String> {
        Box::pin(async move {
            if let Some(link) = req.link.as_deref() {
                validate_in_app_link(link).map_err(ApiError::Invalid)?;
            }
            let now = unix_now();
            if let Some(draft_id) = req.draft_id.as_deref() {
                let mut draft = self
                    .campaigns
                    .get_campaign(draft_id)
                    .await
                    .map_err(ApiError::Internal)?
                    .ok_or(ApiError::NotFound)?;
                if draft.status != "draft" {
                    return Err(ApiError::Conflict(format!(
                        "campaign {draft_id} is {} (expected draft)",
                        draft.status
                    )));
                }
                let channels = if req.channels.is_empty() {
                    vec![Channel::InApp]
                } else {
                    req.channels.clone()
                };
                let (kind, audience_json) = Self::audience_parts(&req.audience);
                draft.title = req.title.clone();
                draft.body = req.body.clone();
                draft.level = req.level.clone();
                draft.link = req.link.clone();
                draft.category = req
                    .category
                    .unwrap_or(MessageCategory::Announce)
                    .as_str()
                    .into();
                draft.audience_kind = kind;
                draft.audience_json = audience_json;
                draft.channels_json = json!(channels
                    .iter()
                    .map(|c| channel_name(*c))
                    .collect::<Vec<_>>());
                self.campaigns
                    .save_campaign(draft)
                    .await
                    .map_err(ApiError::Internal)?;
                return Ok(draft_id.to_string());
            }
            let id = new_campaign_id();
            let row = Self::build_record(
                id.clone(),
                &req,
                RecipientKind::Operator,
                Self::audience_parts(&req.audience),
                "draft",
                ctx.identity.user_id.clone(),
                now,
                None,
            );
            self.campaigns
                .save_campaign(row)
                .await
                .map_err(ApiError::Internal)?;
            Ok(id)
        })
    }

    fn cancel_campaign<'a>(&'a self, _ctx: &'a ModuleContext, id: &'a str) -> MsgFuture<'a, ()> {
        Box::pin(async move {
            let mut camp = self
                .campaigns
                .get_campaign(id)
                .await
                .map_err(ApiError::Internal)?
                .ok_or(ApiError::NotFound)?;
            match camp.status.as_str() {
                "draft" | "queued" | "sending" => {}
                other => {
                    return Err(ApiError::Conflict(format!(
                        "cannot cancel campaign in status {other}"
                    )));
                }
            }
            camp.status = "cancelled".into();
            self.campaigns
                .save_campaign(camp)
                .await
                .map_err(ApiError::Internal)?;
            Ok(())
        })
    }

    fn retry_deliveries<'a>(
        &'a self,
        _ctx: &'a ModuleContext,
        ids: &'a [String],
    ) -> MsgFuture<'a, RetryOutcome> {
        Box::pin(async move {
            let mut outcome = RetryOutcome::default();
            for id in ids {
                let Some(row) = self
                    .campaigns
                    .get_delivery(id)
                    .await
                    .map_err(ApiError::Internal)?
                else {
                    outcome.skipped += 1;
                    continue;
                };
                if !matches!(row.status.as_str(), "failed" | "uncertain")
                    || !matches!(row.channel.as_str(), "email" | "sms")
                    || (row.channel == "sms" && !self.sms.sender().configured)
                {
                    outcome.skipped += 1;
                    continue;
                }
                let channel = match row.channel.as_str() {
                    "email" => Channel::Email,
                    "sms" => Channel::Sms,
                    _ => unreachable!(),
                };
                // Re-resolve when the first attempt had no address: the profile may
                // have gained a contact since, and stale snapshots must not block retry.
                let address = match row
                    .address
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                {
                    Some(address) => address,
                    None => match self
                        .resolve_address(channel, RecipientKind::parse(&row.recipient_kind), &row.user_id)
                        .await?
                    {
                        Some(address) => address,
                        None => {
                            outcome.skipped += 1;
                            continue;
                        }
                    },
                };
                // Opt-outs may have arrived after the failed attempt; re-check
                // consent before re-sending, including newly resolved addresses.
                if self
                    .suppressions
                    .is_suppressed(channel_name(channel), &address)
                    .await
                    .map_err(ApiError::Internal)?
                {
                    outcome.skipped += 1;
                    continue;
                }
                let (title, body) = match (row.title.clone(), row.body.clone()) {
                    (Some(title), Some(body)) => (title, body),
                    _ => match row.campaign_id.as_deref() {
                        Some(campaign_id) => match self
                            .campaigns
                            .get_campaign(campaign_id)
                            .await
                            .map_err(ApiError::Internal)?
                        {
                            Some(camp) => (camp.title, camp.body),
                            None => {
                                outcome.skipped += 1;
                                continue;
                            }
                        },
                        None => {
                            outcome.skipped += 1;
                            continue;
                        }
                    },
                };
                // Atomic failed/uncertain 閳?pending claim (attempts reset to 0).
                if !self
                    .campaigns
                    .claim_retryable_delivery(id, &address, unix_now())
                    .await
                    .map_err(ApiError::Internal)?
                {
                    outcome.skipped += 1;
                    continue;
                }
                if let Some(queue) = &self.queue {
                    let mut envelope = JobEnvelope::new(
                        crate::jobs::JOB_DELIVER,
                        json!({
                            "delivery_id": id,
                            "title": title,
                            "body": body,
                        }),
                    );
                    envelope.unique_key = Some(format!("delivery:{id}"));
                    if let Err(e) = queue.enqueue(envelope).await {
                        let _ = self
                            .campaigns
                            .finish_delivery(
                                id,
                                "failed",
                                Some("permanent".into()),
                                None,
                                None,
                                row.attempts,
                                unix_now(),
                            )
                            .await;
                        tracing::warn!(delivery = %id, error = %e, "messaging retry enqueue failed");
                        outcome.failed += 1;
                        continue;
                    }
                    outcome.retried += 1;
                } else {
                    // No queue: leave pending for the next deliver_once / sweeper.
                            outcome.retried += 1;
                }
            }
            Ok(outcome)
        })
    }

    fn channel_capabilities(&self) -> MsgFuture<'_, ChannelCapabilities> {
        Box::pin(async move {
            let templates = self
                .template_store
                .list()
                .await
                .unwrap_or_default();
            let email_sender = self.email.sender();
            let sms_sender = self.sms.sender();
            let has_signer = self
                .policy
                .as_ref()
                .and_then(|p| p.signer.as_ref())
                .is_some();
            let email_tx = email_sender.configured
                && templates.iter().any(|t| {
                    t.enabled
                        && t.channel == Channel::Email
                        && t.intent == MessageIntent::Transactional
                });
            let email_mkt = email_sender.configured
                && has_signer
                && templates.iter().any(|t| {
                    t.enabled
                        && t.channel == Channel::Email
                        && t.intent == MessageIntent::Marketing
                });
            let sms_tx = sms_sender.configured
                && templates.iter().any(|t| {
                    t.enabled
                        && t.channel == Channel::Sms
                        && t.intent == MessageIntent::Transactional
                        && t.sms_mapping.is_some()
                });
            let sms_mkt = sms_sender.configured
                && has_signer
                && templates.iter().any(|t| {
                    t.enabled
                        && t.channel == Channel::Sms
                        && t.intent == MessageIntent::Marketing
                        && matches!(
                            t.sms_mapping.as_ref().and_then(|m| m.opt_out.as_ref()),
                            Some(forge_module_messaging_api::SmsOptOut::Link { param_key })
                                if !param_key.trim().is_empty()
                        )
                });
            Ok(ChannelCapabilities {
                in_app: ChannelCapabilities::default().in_app,
                email: ChannelCapability {
                    configured: email_sender.configured,
                    driver: email_sender.driver,
                    reason: email_sender.reason,
                    supports_transactional: email_tx,
                    supports_marketing: email_mkt,
                },
                sms: ChannelCapability {
                    configured: sms_sender.configured,
                    driver: sms_sender.driver,
                    reason: sms_sender.reason,
                    supports_transactional: sms_tx,
                    supports_marketing: sms_mkt,
                },
            })
        })
    }
}
