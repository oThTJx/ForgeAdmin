use super::*;

impl MessagePublisher for MessagingService {
    fn notify_user<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        key: &'a IdempotencyKey,
        req: NotifyRequest,
    ) -> MsgFuture<'a, String> {
        let converted = RecipientNotifyRequest {
            recipient: Recipient::operator_in(
                ctx.tenant
                    .as_ref()
                    .map(|tenant| tenant.as_str().to_string())
                    .unwrap_or_else(|| forge_kernel::core::SINGLE_TENANT_ID.to_string()),
                &req.user_id,
            ),
            title: req.title,
            body: req.body,
            level: req.level,
            link: req.link,
            category: req.category,
            source_module: req.source_module,
            channels: req.channels,
        };
        let hash = Self::recipient_notify_payload_hash(&converted);
        Box::pin(async move {
            self.notify_recipient_with_hash(ctx, key, converted, hash)
                .await
        })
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
            let tenant_id = Self::context_tenant_id(ctx)?;
            match self
                .idempotency
                .claim(&tenant_id, SCOPE_CAMPAIGN, key.as_str(), &hash)
                .await
                .map_err(ApiError::Internal)?
            {
                ClaimOutcome::Replay { subject_id } => {
                    // Rows written by the backfill (`payload_hash=''`) skip comparison.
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
                let intent = req.category.unwrap_or(MessageCategory::Announce).intent();
                let tenant = Self::context_tenant(ctx)?;
                self.validate_campaign_sms(&req, &channels, intent, &tenant)
                    .await?;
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
                            "marketing SMS is only allowed 08:00-21:00 Asia/Shanghai".into(),
                        ));
                    }
                }

                // Sync path still resolves up-front so empty audiences fail closed
                // before a durable campaign row is created.
                if !async_path {
                    let ids = self
                        .audience
                        .resolve_user_ids(&req.audience, Some(tenant.as_str()))
                        .await?;
                    if ids.is_empty() {
                        return Err(ApiError::Invalid("audience resolved to zero users".into()));
                    }
                }

                let now = unix_now();
                let created_by = ctx.identity.user_id.clone();
                let initial_status = if async_path { "queued" } else { "sending" };
                let campaign_id = if let Some(draft_id) = req.draft_id.as_deref() {
                    let draft = self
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
                    if draft.tenant_id != tenant {
                        return Err(ApiError::Forbidden);
                    }
                    let updated = Self::build_record(
                        draft.id.clone(),
                        tenant.clone(),
                        &req,
                        RecipientKind::Operator,
                        Self::audience_parts(&req.audience),
                        initial_status,
                        draft.created_by.clone(),
                        draft.created_at_unix,
                        Some(key.as_str().to_string()),
                    );
                    self.campaigns
                        .save_campaign(updated)
                        .await
                        .map_err(ApiError::Internal)?;
                    draft.id
                } else {
                    let id = new_campaign_id();
                    let row = Self::build_record(
                        id.clone(),
                        tenant.clone(),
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
                    .commit(&tenant_id, SCOPE_CAMPAIGN, key.as_str(), &campaign_id)
                    .await
                    .map_err(ApiError::Internal)?;
                committed = true;

                if async_path {
                    self.enqueue_fanout(&campaign_id, None).await?;
                } else {
                    // Sync hosts use the same snapshot/payload path as async fan-out
                    // so SMS mapping and per-recipient opt-out links stay consistent.
                    self.run_fanout_until_idle(&campaign_id).await?;
                }
                Ok(campaign_id)
            }
            .await;

            if result.is_err() && !committed {
                let _ = self
                    .idempotency
                    .release(&tenant_id, SCOPE_CAMPAIGN, key.as_str())
                    .await;
            }
            result
        })
    }

    fn preview_campaign<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        req: &'a CampaignRequest,
    ) -> MsgFuture<'a, CampaignPreview> {
        Box::pin(async move {
            if let Some(link) = req.link.as_deref() {
                validate_in_app_link(link).map_err(ApiError::Invalid)?;
            }
            let tenant = Self::context_tenant(ctx)?;
            let user_ids = self
                .audience
                .resolve_user_ids(&req.audience, Some(tenant.as_str()))
                .await?;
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
                let tenant = Self::context_tenant(ctx)?;
                if draft.tenant_id != tenant {
                    return Err(ApiError::Forbidden);
                }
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
                draft.channels_json =
                    json!(channels.iter().map(|c| c.as_str()).collect::<Vec<_>>());
                self.campaigns
                    .save_campaign(draft)
                    .await
                    .map_err(ApiError::Internal)?;
                return Ok(draft_id.to_string());
            }
            let tenant = Self::context_tenant(ctx)?;
            let id = new_campaign_id();
            let row = Self::build_record(
                id.clone(),
                tenant,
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

    fn cancel_campaign<'a>(&'a self, ctx: &'a ModuleContext, id: &'a str) -> MsgFuture<'a, ()> {
        Box::pin(async move {
            let mut camp = self
                .campaigns
                .get_campaign(id)
                .await
                .map_err(ApiError::Internal)?
                .ok_or(ApiError::NotFound)?;
            if camp.tenant_id != Self::context_tenant(ctx)? {
                return Err(ApiError::Forbidden);
            }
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
        ctx: &'a ModuleContext,
        ids: &'a [String],
    ) -> MsgFuture<'a, RetryOutcome> {
        Box::pin(async move {
            let tenant = Self::context_tenant(ctx)?;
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
                if row.tenant_id != tenant {
                    outcome.skipped += 1;
                    continue;
                }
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
                        .resolve_address(
                            channel,
                            &row.tenant_id,
                            RecipientKind::parse(&row.recipient_kind),
                            &row.user_id,
                        )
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
                    .is_suppressed(&row.tenant_id, channel.as_str(), &address)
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
                // Atomic failed/uncertain — pending claim (attempts reset to 0).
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
                    let _campaign = match row.campaign_id.as_deref() {
                        Some(id) => self
                            .campaigns
                            .get_campaign(id)
                            .await
                            .map_err(ApiError::Internal)?,
                        None => None,
                    };
                    let mut envelope = JobEnvelope::new(
                        job_tenant(&row.tenant_id)?,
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
                .list(forge_kernel::core::SINGLE_TENANT_ID)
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
                    t.enabled && t.channel == Channel::Email && t.intent == MessageIntent::Marketing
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
