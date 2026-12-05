//! MessagePublisher implementation.

use crate::campaign::{
    new_campaign_id, new_delivery_id, CampaignRecord, CampaignStore, DeliveryRecord,
};
use crate::hub::RealtimeHub;
use crate::inbox::{InboxRecord, InboxStore};
use crate::link::validate_in_app_link;
use forge_jobs::{JobEnvelope, JobQueue};
use forge_kernel::core::{IdempotencyKey, ModuleContext};
use crate::channels::LogSmsTransport;
use forge_module_messaging_api::{
    ApiError, Audience, AudienceResolver, CampaignRequest, Channel, EmailTransport,
    MessageCategory, MessagePublisher, MsgFuture, NotifyRequest, SmsTransport,
};
use serde_json::json;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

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
    hub: Arc<RealtimeHub>,
    queue: Option<Arc<dyn JobQueue>>,
    email: Arc<dyn EmailTransport>,
    sms: Arc<dyn SmsTransport>,
    /// Simple in-memory idempotency for notify keys (process-local).
    seen_keys: Mutex<HashSet<String>>,
}

impl MessagingService {
    pub fn new(
        inbox: Arc<dyn InboxStore>,
        campaigns: Arc<dyn CampaignStore>,
        audience: Arc<dyn AudienceResolver>,
        hub: Arc<RealtimeHub>,
        queue: Option<Arc<dyn JobQueue>>,
        email: Arc<dyn EmailTransport>,
    ) -> Self {
        Self {
            inbox,
            campaigns,
            audience,
            hub,
            queue,
            email,
            sms: Arc::new(LogSmsTransport),
            seen_keys: Mutex::new(HashSet::new()),
        }
    }

    async fn deliver_inline(
        &self,
        ch: Channel,
        user_id: &str,
        title: &str,
        body: &str,
    ) -> Result<(), ApiError> {
        match ch {
            Channel::Email => self.email.send(user_id, title, body).await,
            Channel::Sms => self.sms.send(user_id, body).await,
            Channel::InApp => Ok(()),
        }
    }

    fn claim_key(&self, key: &IdempotencyKey) -> bool {
        let mut g = self.seen_keys.lock().unwrap_or_else(|e| e.into_inner());
        g.insert(key.as_str().to_string())
    }
}

fn channel_name(ch: Channel) -> &'static str {
    match ch {
        Channel::InApp => "in_app",
        Channel::Email => "email",
        Channel::Sms => "sms",
    }
}

fn parse_channels(v: &serde_json::Value) -> Vec<Channel> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| match x.as_str() {
            Some("email") => Some(Channel::Email),
            Some("sms") => Some(Channel::Sms),
            Some("in_app") => Some(Channel::InApp),
            _ => None,
        })
        .collect()
}

impl MessagePublisher for MessagingService {
    fn notify_user<'a>(
        &'a self,
        _ctx: &'a ModuleContext,
        key: &'a IdempotencyKey,
        req: NotifyRequest,
    ) -> MsgFuture<'a, String> {
        Box::pin(async move {
            if !self.claim_key(key) {
                return Ok(format!("idempotent:{key}"));
            }
            if let Some(link) = req.link.as_deref() {
                validate_in_app_link(link).map_err(ApiError::Invalid)?;
            }
            let channels = if req.channels.is_empty() {
                vec![Channel::InApp]
            } else {
                req.channels.clone()
            };
            let now = unix_now();
            let mut notification_id = String::new();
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
                notification_id = row.id.clone();
                self.inbox
                    .create(row.clone())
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
                let delivery_id = new_delivery_id();
                self.campaigns
                    .save_delivery(DeliveryRecord {
                        id: delivery_id.clone(),
                        campaign_id: None,
                        notification_id: if notification_id.is_empty() {
                            None
                        } else {
                            Some(notification_id.clone())
                        },
                        user_id: req.user_id.clone(),
                        channel: channel_name(ch).into(),
                        address: None,
                        status: "pending".into(),
                        error: None,
                        attempts: 0,
                        updated_at_unix: now,
                    })
                    .await
                    .map_err(ApiError::Internal)?;
                if let Some(queue) = &self.queue {
                    let envelope = JobEnvelope::new(
                        "messaging.deliver",
                        json!({ "delivery_id": delivery_id, "title": req.title, "body": req.body }),
                    );
                    queue
                        .enqueue(envelope)
                        .await
                        .map_err(|e| ApiError::Internal(e.to_string()))?;
                } else {
                    self.deliver_inline(ch, &req.user_id, &req.title, &req.body)
                        .await?;
                    self.campaigns
                        .update_delivery_status(&delivery_id, "sent", None, 1, unix_now())
                        .await
                        .map_err(ApiError::Internal)?;
                }
            }
            Ok(if notification_id.is_empty() {
                key.as_str().to_string()
            } else {
                notification_id
            })
        })
    }

    fn publish_campaign<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        key: &'a IdempotencyKey,
        req: CampaignRequest,
    ) -> MsgFuture<'a, String> {
        Box::pin(async move {
            if !self.claim_key(key) {
                return Ok(format!("idempotent:{key}"));
            }
            if let Some(link) = req.link.as_deref() {
                validate_in_app_link(link).map_err(ApiError::Invalid)?;
            }
            let channels = if req.channels.is_empty() {
                vec![Channel::InApp]
            } else {
                req.channels.clone()
            };
            let user_ids = self
                .audience
                .resolve_user_ids(&req.audience)
                .await
                .map_err(|e| e)?;
            if user_ids.is_empty() {
                return Err(ApiError::Invalid("audience resolved to zero users".into()));
            }
            let now = unix_now();
            let campaign_id = new_campaign_id();
            let (audience_kind, audience_json) = match &req.audience {
                Audience::All => ("all".into(), json!({})),
                Audience::Users { ids } => ("users".into(), json!({ "ids": ids })),
                Audience::Roles { ids } => ("roles".into(), json!({ "ids": ids })),
                Audience::Depts { ids } => ("depts".into(), json!({ "ids": ids })),
            };
            let created_by = ctx.identity.user_id.clone();
            self.campaigns
                .save_campaign(CampaignRecord {
                    id: campaign_id.clone(),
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
                    status: "queued".into(),
                    created_by,
                    created_at_unix: now,
                    sent_at_unix: None,
                })
                .await
                .map_err(ApiError::Internal)?;

            for user_id in user_ids {
                let mut note_id = None;
                if channels.contains(&Channel::InApp) {
                    let mut row =
                        InboxRecord::new(&user_id, &req.title, &req.body, now);
                    row.level = req.level.clone();
                    row.link = req.link.clone();
                    row.category = MessageCategory::Announce.as_str().into();
                    row.campaign_id = Some(campaign_id.clone());
                    row.source_module = Some(crate::MODULE_ID.into());
                    note_id = Some(row.id.clone());
                    self.inbox
                        .create(row.clone())
                        .await
                        .map_err(ApiError::Internal)?;
                    self.hub.publish_notification(
                        &user_id,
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
                    let delivery_id = new_delivery_id();
                    self.campaigns
                        .save_delivery(DeliveryRecord {
                            id: delivery_id.clone(),
                            campaign_id: Some(campaign_id.clone()),
                            notification_id: note_id.clone(),
                            user_id: user_id.clone(),
                            channel: channel_name(ch).into(),
                            address: None,
                            status: "pending".into(),
                            error: None,
                            attempts: 0,
                            updated_at_unix: now,
                        })
                        .await
                        .map_err(ApiError::Internal)?;
                    if let Some(queue) = &self.queue {
                        let envelope = JobEnvelope::new(
                            "messaging.deliver",
                            json!({
                                "delivery_id": delivery_id,
                                "title": req.title,
                                "body": req.body,
                            }),
                        );
                        queue
                            .enqueue(envelope)
                            .await
                            .map_err(|e| ApiError::Internal(e.to_string()))?;
                    } else {
                        self.deliver_inline(ch, &user_id, &req.title, &req.body)
                            .await?;
                        self.campaigns
                            .update_delivery_status(&delivery_id, "sent", None, 1, unix_now())
                            .await
                            .map_err(ApiError::Internal)?;
                    }
                }
            }

            let mut camp = self
                .campaigns
                .get_campaign(&campaign_id)
                .await
                .map_err(ApiError::Internal)?
                .ok_or_else(|| ApiError::Internal("campaign missing after save".into()))?;
            camp.status = "sent".into();
            camp.sent_at_unix = Some(unix_now());
            self.campaigns
                .save_campaign(camp)
                .await
                .map_err(ApiError::Internal)?;
            let _ = parse_channels; // keep helper available for future reload paths
            Ok(campaign_id)
        })
    }
}
