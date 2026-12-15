use super::*;

impl MessagingService {
    /// Publish-time email gate: the UI is not the authority.
    pub(super) async fn validate_campaign_email(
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
        Err(ApiError::Invalid(caps.email.reason.unwrap_or_else(|| {
            "email channel is not available for this intent".into()
        })))
    }

    pub(super) async fn validate_campaign_sms(
        &self,
        req: &CampaignRequest,
        channels: &[Channel],
        intent: MessageIntent,
        tenant: &str,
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
        let template = self.load_sms_template(key, locale, tenant).await?;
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

    pub(super) async fn load_sms_template(
        &self,
        key: &str,
        locale: MessageLocale,
        tenant: &str,
    ) -> Result<forge_module_messaging_api::MessageTemplate, ApiError> {
        if let Some(row) = self
            .template_store
            .get(key, Channel::Sms, locale, tenant)
            .await
            .map_err(ApiError::Internal)?
        {
            return Ok(row);
        }
        if locale != MessageLocale::Zh {
            if let Some(row) = self
                .template_store
                .get(key, Channel::Sms, MessageLocale::Zh, tenant)
                .await
                .map_err(ApiError::Internal)?
            {
                return Ok(row);
            }
        }
        Err(ApiError::Invalid(format!("SMS template '{key}' not found")))
    }

    /// Audience JSON carries audience data only; the owning tenant is the
    /// `messaging_campaigns.tenant_id` column (ADR-031 §1).
    pub(super) fn audience_parts(audience: &Audience) -> (String, serde_json::Value) {
        let body = match audience {
            Audience::All => json!({}),
            Audience::Users { ids } => json!({ "ids": ids }),
            Audience::Roles { ids } => json!({ "ids": ids }),
            Audience::Depts { ids } => json!({ "ids": ids }),
        };
        let kind = match audience {
            Audience::All => "all",
            Audience::Users { .. } => "users",
            Audience::Roles { .. } => "roles",
            Audience::Depts { .. } => "depts",
        };
        (kind.into(), body)
    }

    /// Campaign tenant authority: the row column, never audience JSON.
    pub(super) fn tenant_from_record(camp: &CampaignRecord) -> Option<&str> {
        Some(camp.tenant_id.as_str())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_record(
        id: String,
        tenant_id: String,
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
            tenant_id,
            title: req.title.clone(),
            body: req.body.clone(),
            level: req.level.clone(),
            link: req.link.clone(),
            audience_kind,
            audience_json,
            channels_json: json!(channels.iter().map(|c| c.as_str()).collect::<Vec<_>>()),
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

    pub(super) fn campaign_payload_hash(req: &CampaignRequest) -> String {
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

    pub(super) fn recipient_notify_payload_hash(req: &RecipientNotifyRequest) -> String {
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

    /// Resolve the targets of an already-stored campaign inside its own identity
    /// space. Only operator campaigns are publishable.
    pub(super) async fn resolve_record_targets(
        &self,
        camp: &CampaignRecord,
        kind: RecipientKind,
    ) -> Result<Vec<String>, ApiError> {
        match kind {
            RecipientKind::Operator => {
                let audience = Self::audience_from_record(camp)?;
                let tenant = Self::tenant_from_record(camp);
                self.audience.resolve_user_ids(&audience, tenant).await
            }
            RecipientKind::Member => Err(ApiError::Invalid(
                "member campaigns are not supported".into(),
            )),
        }
    }

    pub(super) fn audience_from_record(camp: &CampaignRecord) -> Result<Audience, ApiError> {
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
            other => Err(ApiError::Internal(format!("unknown audience_kind {other}"))),
        }
    }

    pub(super) fn channels_from_record(camp: &CampaignRecord) -> Vec<Channel> {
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
}
