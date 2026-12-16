use super::*;

pub(super) async fn list_deliveries(
    user: CurrentUser,
    State(store): State<SharedCampaigns>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.delivery.read")?;
    let (start, limit) = parse_page(&params)?;
    let mut filter = DeliveryListFilter::page(start, limit);
    filter.tenant_id = actor_tenant(&user);
    if let Some(campaign_id) = params.get("campaign_id").filter(|s| !s.trim().is_empty()) {
        filter.campaign_id = Some(campaign_id.clone());
    }
    if let Some(status) = params.get("status") {
        filter = filter.with_status(status);
    }
    if let (Some(_), Some(campaign_id)) =
        (filter.tenant_id.as_deref(), filter.campaign_id.as_deref())
    {
        let campaign = store
            .get_campaign(campaign_id)
            .await
            .map_err(WebError::Internal)?
            .ok_or(WebError::NotFound)?;
        if !campaign_visible(&campaign, &user) {
            return Err(WebError::NotFound);
        }
    }
    let stats = if filter.tenant_id.is_none() || filter.campaign_id.is_some() {
        store
            .delivery_stats(
                actor_tenant(&user).as_deref(),
                filter.campaign_id.as_deref(),
            )
            .await
            .map_err(WebError::Internal)?
    } else {
        Default::default()
    };
    let (rows, total) = store
        .list_deliveries(filter)
        .await
        .map_err(WebError::Internal)?;
    let plaintext = want_plaintext_pii(&user, &params);
    let data: Vec<Value> = rows
        .iter()
        .map(|row| delivery_json(row, plaintext))
        .collect();
    Ok(Json(
        json!({ "data": data, "total": total, "stats": stats }),
    ))
}

pub(super) async fn retry_deliveries_route(
    user: CurrentUser,
    State(MessagingTenantScoped(tenant_scoped)): State<MessagingTenantScoped>,
    State(store): State<SharedCampaigns>,
    State(publisher): State<SharedPublisher>,
    State(audit): State<SharedAudit>,
    Json(input): Json<RetryIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.send")?;
    if input.ids.is_empty() {
        return Err(WebError::BadRequest("ids required".into()));
    }
    if input.ids.len() > RETRY_BATCH_MAX {
        return Err(WebError::BadRequest(format!(
            "at most {RETRY_BATCH_MAX} deliveries per retry"
        )));
    }
    if let Some(tenant) = actor_tenant(&user) {
        for id in &input.ids {
            let delivery = store
                .get_delivery(id)
                .await
                .map_err(WebError::Internal)?
                .ok_or(WebError::NotFound)?;
            let campaign = match delivery.campaign_id.as_deref() {
                Some(campaign_id) => store
                    .get_campaign(campaign_id)
                    .await
                    .map_err(WebError::Internal)?
                    .ok_or(WebError::NotFound)?,
                None => return Err(WebError::NotFound),
            };
            if campaign
                .audience_json
                .get("_tenant")
                .and_then(Value::as_str)
                != Some(tenant.as_str())
            {
                return Err(WebError::NotFound);
            }
        }
    }
    let outcome = publisher
        .retry_deliveries(&user_ctx(&user, tenant_scoped)?, &input.ids)
        .await
        .map_err(map_api)?;
    let _ = audit
        .append(AuditEntry::new(
            Some(user.user.id.clone()),
            "messaging.deliveries",
            None,
            "retry",
            None,
            Some(json!({
                "ids": input.ids,
                "retried": outcome.retried,
                "failed": outcome.failed,
                "skipped": outcome.skipped,
            })),
        ))
        .await;
    Ok(Json(json!({ "data": outcome })))
}

pub(super) async fn retry_campaign_failed(
    user: CurrentUser,
    Path(id): Path<String>,
    State(MessagingTenantScoped(tenant_scoped)): State<MessagingTenantScoped>,
    State(store): State<SharedCampaigns>,
    State(publisher): State<SharedPublisher>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.send")?;
    if store
        .get_campaign(&id)
        .await
        .map_err(WebError::Internal)?
        .is_none_or(|campaign| !campaign_visible(&campaign, &user))
    {
        return Err(WebError::NotFound);
    }
    let mut failed = store
        .list_failed_deliveries(Some(&id), RETRY_BATCH_MAX as u64 + 1)
        .await
        .map_err(WebError::Internal)?;
    let truncated = failed.len() > RETRY_BATCH_MAX;
    failed.truncate(RETRY_BATCH_MAX);
    let ids: Vec<String> = failed.into_iter().map(|row| row.id).collect();
    let outcome = if ids.is_empty() {
        forge_module_messaging_api::RetryOutcome::default()
    } else {
        publisher
            .retry_deliveries(&user_ctx(&user, tenant_scoped)?, &ids)
            .await
            .map_err(map_api)?
    };
    let _ = audit
        .append(AuditEntry::new(
            Some(user.user.id.clone()),
            "messaging.campaigns",
            Some(id.clone()),
            "retry-failed",
            None,
            Some(json!({
                "retried": outcome.retried,
                "failed": outcome.failed,
                "skipped": outcome.skipped,
                "truncated": truncated,
            })),
        ))
        .await;
    Ok(Json(json!({
        "data": outcome,
        "truncated": truncated,
    })))
}

pub(super) async fn export_deliveries(
    user: CurrentUser,
    State(store): State<SharedCampaigns>,
    State(audit): State<SharedAudit>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Response, WebError> {
    require_perm(&user, "messaging.delivery.read")?;
    let mut filter = DeliveryListFilter::page(0, 10_000);
    filter.tenant_id = actor_tenant(&user);
    if let Some(campaign_id) = params.get("campaign_id").filter(|s| !s.trim().is_empty()) {
        filter.campaign_id = Some(campaign_id.clone());
    }
    if let Some(status) = params.get("status") {
        filter = filter.with_status(status);
    }
    if let (Some(_), Some(campaign_id)) =
        (filter.tenant_id.as_deref(), filter.campaign_id.as_deref())
    {
        let campaign = store
            .get_campaign(campaign_id)
            .await
            .map_err(WebError::Internal)?
            .ok_or(WebError::NotFound)?;
        if !campaign_visible(&campaign, &user) {
            return Err(WebError::NotFound);
        }
    }
    let (rows, _) = store
        .list_deliveries(filter)
        .await
        .map_err(WebError::Internal)?;
    let row_count = rows.len();
    let plaintext = want_plaintext_pii(&user, &params);
    let csv = deliveries_to_csv(&rows, plaintext);
    let _ = audit
        .append(AuditEntry::new(
            Some(user.user.id.clone()),
            "messaging.deliveries",
            params.get("campaign_id").cloned(),
            "export",
            None,
            Some(json!({
                "rows": row_count,
                "campaign_id": params.get("campaign_id"),
                "status": params.get("status"),
                "include_address": plaintext,
            })),
        ))
        .await;
    let mut headers = http::HeaderMap::new();
    headers.insert(
        http::header::CONTENT_TYPE,
        http::HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    headers.insert(
        http::header::CONTENT_DISPOSITION,
        http::HeaderValue::from_static("attachment; filename=\"deliveries.csv\""),
    );
    Ok((http::StatusCode::OK, headers, bytes::Bytes::from(csv)).into_response())
}

pub(super) async fn channel_capabilities(
    user: CurrentUser,
    State(publisher): State<SharedPublisher>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.read")
        .or_else(|_| require_perm(&user, "messaging.campaign.send"))
        .or_else(|_| require_perm(&user, "messaging.campaign.create"))?;
    let caps = publisher
        .channel_capabilities()
        .await
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    Ok(Json(json!({ "data": caps })))
}
