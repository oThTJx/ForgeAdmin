use super::*;
use crate::hub::RealtimeKey;

impl MessagingService {
    pub(super) async fn enqueue_fanout(
        &self,
        campaign_id: &str,
        cursor: Option<&str>,
    ) -> Result<(), ApiError> {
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
        let tenant = job_tenant(&camp.tenant_id).map_err(|error| error.to_string())?;
        let mut envelope = JobEnvelope::new(
            tenant,
            crate::jobs::JOB_FANOUT,
            json!({ "campaign_id": campaign_id }),
        );
        envelope.unique_key = Some(if cursor.is_empty() {
            format!("fanout:{campaign_id}")
        } else {
            format!("fanout:{campaign_id}:after:{cursor}")
        });
        queue.enqueue(envelope).await.map_err(|e| e.to_string())?;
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
        let tenant = Self::row_tenant(&camp.tenant_id)?;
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
                .insert_many(&tenant, campaign_id, kind, &user_ids)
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
            .page_after(&tenant, campaign_id, kind, &cursor, FANOUT_PAGE_SIZE)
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
                                camp.tenant_id.as_str(),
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
                        // Campaigns are tenant-domain only — never write platform inbox.
                        data_scope: forge_module_messaging_api::InboxDataScope::Tenant,
                        tenant_id: camp.tenant_id.clone(),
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
                            &RealtimeKey::new(
                                user_id,
                                forge_auth::TenantBinding::tenant(camp.tenant_id.clone()),
                            ),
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
                let address = self
                    .resolve_address(ch, &camp.tenant_id, camp_kind, user_id)
                    .await?;
                let channel = ch.as_str();
                let delivery_id =
                    deterministic_delivery_id(camp_kind, campaign_id, user_id, channel);
                let intent = MessageCategory::parse(&camp.category).intent();
                let unsubscribe_url = if intent.is_marketing() {
                    self.policy.as_ref().and_then(|p| {
                        p.signer
                            .as_ref()
                            .map(|s| s.unsubscribe_url(&camp.tenant_id, user_id, ch))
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
                        rendered
                            .subject
                            .clone()
                            .unwrap_or_else(|| camp.title.clone()),
                        rendered.text.clone(),
                        payload,
                    )
                } else if ch == Channel::Sms {
                    let key = camp.sms_template_key.as_deref().ok_or_else(|| {
                        ApiError::Invalid("SMS campaign missing sms_template_key".into())
                    })?;
                    let locale = MessageLocale::parse(&camp.locale).unwrap_or_default();
                    let template = self.load_sms_template(key, locale, &camp.tenant_id).await?;
                    let mapping = require_sms_mapping(&template, intent)?;
                    let sms_params: BTreeMap<String, String> = camp
                        .sms_params_json
                        .as_object()
                        .map(|obj| {
                            obj.iter()
                                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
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
                    let params =
                        sms_delivery_params(&mapping, &sms_params, unsubscribe_url.as_deref());
                    let payload =
                        rendered_sms_json(&mapping, &params, &rendered.text, address.as_deref());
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
                        tenant_id: camp.tenant_id.clone(),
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
                        job_tenant(&camp.tenant_id)?,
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
                } else if address.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                    // Sync fallback when no queue is bound — reuse claim/send path.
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
}
