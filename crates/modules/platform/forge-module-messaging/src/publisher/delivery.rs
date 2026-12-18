use super::*;
use crate::hub::RealtimeKey;

impl MessagingService {
    const DELIVERY_LEASE_SECS: u64 = 120;

    const MAX_DELIVERY_ATTEMPTS: u32 = 5;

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
        let tenant = Self::recipient_tenant(&recipient)?;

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
            .claim(&tenant, SCOPE_NOTIFY, key.as_str(), &hash)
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
                    let binding = match recipient.data_scope {
                        forge_module_messaging_api::InboxDataScope::Deployment => {
                            forge_auth::TenantBinding::Global
                        }
                        forge_module_messaging_api::InboxDataScope::Tenant => {
                            forge_auth::TenantBinding::tenant(recipient.tenant_id.clone())
                        }
                    };
                    self.hub.publish_notification(
                        &RealtimeKey::new(&recipient.id, binding),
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
                    &recipient.tenant_id,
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
                .commit(&tenant, SCOPE_NOTIFY, key.as_str(), &subject_id)
                .await
                .map_err(ApiError::Internal)?;
            Ok(subject_id.clone())
        }
        .await;

        if result.is_err() {
            let _ = self
                .idempotency
                .release(&tenant, SCOPE_NOTIFY, key.as_str())
                .await;
        }
        result
    }

    pub(super) async fn resolve_address(
        &self,
        ch: Channel,
        tenant: &str,
        kind: RecipientKind,
        user_id: &str,
    ) -> Result<Option<String>, ApiError> {
        let recipient = Recipient {
            kind,
            id: user_id.to_string(),
            data_scope: forge_module_messaging_api::InboxDataScope::Tenant,
            tenant_id: tenant.to_string(),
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

    /// Deliver one channel attempt. Missing address / disabled SMS — `failed`, never `sent`.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn deliver_channel(
        &self,
        ch: Channel,
        tenant: &str,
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
                .save_delivery(delivery_record(
                    delivery_id,
                    tenant.to_string(),
                    campaign_id,
                    notification_id,
                    user_id,
                    kind,
                    ch,
                    DeliveryOutcome {
                        address: None,
                        status: "failed",
                        error: Some(reason),
                        attempts: 1,
                        error_class: Some("disabled"),
                    },
                    now,
                    title,
                    body,
                ))
                .await
                .map_err(ApiError::Internal)?;
            return Ok(());
        }

        let address = self.resolve_address(ch, tenant, kind, user_id).await?;
        let Some(address) = address else {
            self.campaigns
                .save_delivery(delivery_record(
                    delivery_id,
                    tenant.to_string(),
                    campaign_id,
                    notification_id,
                    user_id,
                    kind,
                    ch,
                    DeliveryOutcome {
                        address: None,
                        status: "failed",
                        error: Some(format!(
                            "missing {} for user {user_id}",
                            match ch {
                                Channel::Email => "email",
                                Channel::Sms => "phone",
                                Channel::InApp => "address",
                            }
                        )),
                        attempts: 1,
                        error_class: Some("permanent"),
                    },
                    now,
                    title,
                    body,
                ))
                .await
                .map_err(ApiError::Internal)?;
            return Ok(());
        };

        if self
            .suppressions
            .is_suppressed(tenant, ch.as_str(), &address)
            .await
            .map_err(ApiError::Internal)?
        {
            self.campaigns
                .save_delivery(delivery_record(
                    delivery_id,
                    tenant.to_string(),
                    campaign_id,
                    notification_id,
                    user_id,
                    kind,
                    ch,
                    DeliveryOutcome {
                        address: Some(address),
                        status: "skipped",
                        error: Some("suppressed".into()),
                        attempts: 0,
                        error_class: None,
                    },
                    now,
                    title,
                    body,
                ))
                .await
                .map_err(ApiError::Internal)?;
            return Ok(());
        }

        let campaign_id_owned = campaign_id.clone();
        self.campaigns
            .save_delivery(delivery_record(
                delivery_id.clone(),
                tenant.to_string(),
                campaign_id,
                notification_id,
                user_id,
                kind,
                ch,
                DeliveryOutcome {
                    address: Some(address.clone()),
                    status: "pending",
                    error: None,
                    attempts: 0,
                    error_class: None,
                },
                now,
                title,
                body,
            ))
            .await
            .map_err(ApiError::Internal)?;

        if let Some(queue) = &self.queue {
            let campaign = match campaign_id_owned.as_deref() {
                Some(id) => self
                    .campaigns
                    .get_campaign(id)
                    .await
                    .map_err(ApiError::Internal)?,
                None => None,
            };
            let _ = campaign;
            let envelope = JobEnvelope::new(
                job_tenant(tenant)?,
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

    /// One channel attempt with a typed outcome. Campaign SMS stays closed until
    /// the business template mapping exists (Task 15 wires it).
    pub(super) async fn deliver_message(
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

    pub(super) async fn deliver_sms_from_payload(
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

    pub(super) fn unconfigured_sender(&self, ch: Channel) -> Option<SenderInfo> {
        let sender = match ch {
            Channel::InApp => return None,
            Channel::Email => self.email.sender(),
            Channel::Sms => self.sms.sender(),
        };
        (!sender.configured).then_some(sender)
    }

    pub(super) fn backoff_secs(attempts: u32) -> u64 {
        match attempts {
            0 | 1 => 1,
            2 => 2,
            3 => 4,
            4 => 8,
            _ => 16,
        }
    }

    /// Claim — send — finish/defer for one delivery. Duplicate claims are no-ops.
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
            .is_suppressed(&row.tenant_id, channel.as_str(), address)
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
            .or_else(|| {
                campaign
                    .as_ref()
                    .and_then(|c| c.sms_template_key.as_deref())
            })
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
                    &row.tenant_id,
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
                        .finish_delivery(delivery_id, "skipped", None, None, None, attempts, now)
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
                    channel = %channel.as_str(),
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
                    channel = %channel.as_str(),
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
                    job_tenant(&row.tenant_id)?,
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
}
