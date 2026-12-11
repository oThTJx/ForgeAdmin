//! MessagePublisher implementation.

use crate::campaign::{
    new_campaign_id, new_delivery_id, CampaignRecord, CampaignStore, DeliveryRecord,
};
use crate::hub::RealtimeHub;
use crate::idempotency::{
    payload_hash_json, ClaimOutcome, IdempotencyStore, MemoryIdempotencyStore, SCOPE_NOTIFY,
};
use crate::inbox::{InboxRecord, InboxStore};
use crate::link::validate_in_app_link;
use crate::suppress::SuppressionStore;
use forge_jobs::{JobEnvelope, JobQueue};
use forge_kernel::core::{IdempotencyKey, ModuleContext};
use forge_module_messaging_api::{
    ApiError, Audience, AudienceResolver, CampaignPreview, CampaignRequest, Channel,
    ChannelCapabilities, ChannelCapability, EmailMessage, EmailTransport, MessageCategory,
    MessagePublisher, MsgFuture, NotifyRequest, RecipientDirectory, RetryOutcome, SendError,
    SendErrorClass, SenderInfo, SmsMessage, SmsTransport,
};
use serde_json::json;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Recipients processed per yield so large audiences never block a request forever.
pub const FANOUT_CHUNK_SIZE: usize = 50;
const PREVIEW_SAMPLE: usize = 10;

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
        })
    }

    async fn resolve_address(
        &self,
        ch: Channel,
        user_id: &str,
    ) -> Result<Option<String>, ApiError> {
        let contact = self.recipients.lookup(user_id).await?.unwrap_or_default();
        Ok(match ch {
            Channel::Email => contact.email.filter(|s| !s.trim().is_empty()),
            Channel::Sms => contact.phone.filter(|s| !s.trim().is_empty()),
            Channel::InApp => None,
        })
    }

    /// Deliver one channel attempt. Missing address / disabled SMS → `failed`, never `sent`.
    async fn deliver_channel(
        &self,
        ch: Channel,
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

        let address = self.resolve_address(ch, user_id).await?;
        let Some(address) = address else {
            self.campaigns
                .save_delivery(DeliveryRecord {
                    id: delivery_id,
                    campaign_id,
                    notification_id,
                    user_id: user_id.into(),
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
            .deliver_message(ch, &address, title, body)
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
    ) -> Result<forge_module_messaging_api::DeliveryReceipt, SendError> {
        match ch {
            Channel::InApp => Ok(forge_module_messaging_api::DeliveryReceipt::accepted(None)),
            Channel::Email => {
                let message = EmailMessage {
                    to: address.to_string(),
                    subject: title.to_string(),
                    text: body.to_string(),
                    html: None,
                    reply_to: None,
                    list_unsubscribe: None,
                    auto_submitted: false,
                    message_id: None,
                };
                self.email.send(&message).await
            }
            Channel::Sms => {
                let _ = SmsMessage::new(address, "", Vec::new());
                Err(SendError::new(
                    SendErrorClass::Permanent,
                    "SMS campaign requires a provider template mapping",
                ))
            }
        }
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

    fn payload_matches(existing: &CampaignRecord, req: &CampaignRequest) -> bool {
        let (kind, aj) = Self::audience_parts(&req.audience);
        let channels = if req.channels.is_empty() {
            vec![Channel::InApp]
        } else {
            req.channels.clone()
        };
        let channels_json = json!(channels
            .iter()
            .map(|c| channel_name(*c))
            .collect::<Vec<_>>());
        existing.title == req.title
            && existing.body == req.body
            && existing.level == req.level
            && existing.link == req.link
            && existing.category == req.category.unwrap_or(MessageCategory::Announce).as_str()
            && existing.audience_kind == kind
            && existing.audience_json == aj
            && existing.channels_json == channels_json
            && match req.draft_id.as_deref() {
                Some(id) => existing.id == id,
                None => true,
            }
    }

    fn build_record(
        id: String,
        req: &CampaignRequest,
        status: &str,
        created_by: Option<String>,
        now: u64,
        idempotency_key: Option<String>,
    ) -> CampaignRecord {
        let (audience_kind, audience_json) = Self::audience_parts(&req.audience);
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
        }
    }

    async fn fan_out(
        &self,
        campaign_id: &str,
        req: &CampaignRequest,
        channels: &[Channel],
        user_ids: &[String],
        now: u64,
    ) -> Result<(), ApiError> {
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
                    let mut row = InboxRecord::new(user_id, &req.title, &req.body, now);
                    row.level = req.level.clone();
                    row.link = req.link.clone();
                    row.category = req
                        .category
                        .unwrap_or(MessageCategory::Announce)
                        .as_str()
                        .into();
                    row.campaign_id = Some(campaign_id.to_string());
                    row.source_module = Some(crate::MODULE_ID.into());
                    note_id = Some(row.id.clone());
                    self.inbox
                        .create(row.clone())
                        .await
                        .map_err(ApiError::Internal)?;
                    self.hub.publish_notification(
                        user_id,
                        json!({
                            "id": row.id,
                            "title": row.title,
                            "level": row.level,
                            "campaign_id": campaign_id,
                            "unread_hint": true,
                        }),
                    );
                }
                for ch in channels.iter().copied().filter(|c| *c != Channel::InApp) {
                    self.deliver_channel(
                        ch,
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
        _ctx: &'a ModuleContext,
        key: &'a IdempotencyKey,
        req: NotifyRequest,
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
            let now = unix_now();
            let hash = Self::notify_payload_hash(&req);

            // Generate the inbox id before claiming so commit can record it.
            let mut inbox_row = None;
            if channels.contains(&Channel::InApp) {
                let mut row = InboxRecord::new(&req.user_id, &req.title, &req.body, now);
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
                    self.inbox
                        .create_if_absent(row.clone())
                        .await
                        .map_err(ApiError::Internal)?;
                    self.hub.publish_notification(
                        &req.user_id,
                        json!({
                            "id": row.id,
                            "title": row.title,
                            "level": row.level,
                            "unread_hint": true,
                        }),
                    );
                }
                for ch in channels.into_iter().filter(|c| *c != Channel::InApp) {
                    self.deliver_channel(
                        ch,
                        &req.user_id,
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
        })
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

            if let Some(existing) = self
                .campaigns
                .get_by_idempotency_key(key.as_str())
                .await
                .map_err(ApiError::Internal)?
            {
                if Self::payload_matches(&existing, &req) {
                    return Ok(existing.id);
                }
                return Err(ApiError::Conflict(
                    "Idempotency-Key already used with a different payload".into(),
                ));
            }

            let channels = if req.channels.is_empty() {
                vec![Channel::InApp]
            } else {
                req.channels.clone()
            };
            let user_ids = self.audience.resolve_user_ids(&req.audience).await?;
            if user_ids.is_empty() {
                return Err(ApiError::Invalid("audience resolved to zero users".into()));
            }

            let now = unix_now();
            let created_by = ctx.identity.user_id.clone();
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
                draft.status = "sending".into();
                draft.idempotency_key = Some(key.as_str().to_string());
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
                    "sending",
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

            self.fan_out(&campaign_id, &req, &channels, &user_ids, now)
                .await?;

            let mut camp = self
                .campaigns
                .get_campaign(&campaign_id)
                .await
                .map_err(ApiError::Internal)?
                .ok_or_else(|| ApiError::Internal("campaign missing after save".into()))?;
            if camp.status != "cancelled" {
                camp.status = "sent".into();
                camp.sent_at_unix = Some(unix_now());
                self.campaigns
                    .save_campaign(camp)
                    .await
                    .map_err(ApiError::Internal)?;
            }
            Ok(campaign_id)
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
                if row.status != "failed"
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
                    None => match self.resolve_address(channel, &row.user_id).await? {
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
                // Atomic failed -> pending claim: only one retry (or worker) wins,
                // so the same attempt can never be queued twice.
                if !self
                    .campaigns
                    .claim_failed_delivery(id, &address, unix_now())
                    .await
                    .map_err(ApiError::Internal)?
                {
                    outcome.skipped += 1;
                    continue;
                }
                if let Some(queue) = &self.queue {
                    let envelope = JobEnvelope::new(
                        "messaging.deliver",
                        json!({
                            "delivery_id": id,
                            "title": title,
                            "body": body,
                        }),
                    );
                    if let Err(e) = queue.enqueue(envelope).await {
                        let _ = self
                            .campaigns
                            .update_delivery_status(
                                id,
                                "failed",
                                Some(format!("requeue failed: {e}")),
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
                    let attempts = row.attempts.saturating_add(1);
                    let channel = match row.channel.as_str() {
                        "sms" => Channel::Sms,
                        _ => Channel::Email,
                    };
                    let result = self.deliver_message(channel, &address, &title, &body).await;
                    match result {
                        Ok(_) => {
                            self.campaigns
                                .update_delivery_status(id, "sent", None, attempts, unix_now())
                                .await
                                .map_err(ApiError::Internal)?;
                            outcome.retried += 1;
                        }
                        Err(e) => {
                            self.campaigns
                                .update_delivery_status(
                                    id,
                                    "failed",
                                    Some(e.to_string()),
                                    attempts,
                                    unix_now(),
                                )
                                .await
                                .map_err(ApiError::Internal)?;
                            outcome.failed += 1;
                        }
                    }
                }
            }
            Ok(outcome)
        })
    }

    fn channel_capabilities(&self) -> MsgFuture<'_, ChannelCapabilities> {
        Box::pin(async move {
            Ok(ChannelCapabilities {
                in_app: ChannelCapabilities::default().in_app,
                email: capability_from(self.email.sender()),
                sms: capability_from(self.sms.sender()),
            })
        })
    }
}

fn capability_from(sender: SenderInfo) -> ChannelCapability {
    let configured = sender.configured;
    ChannelCapability {
        configured,
        driver: sender.driver,
        reason: sender.reason,
        supports_transactional: configured,
        supports_marketing: false,
    }
}
