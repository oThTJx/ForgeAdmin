use super::*;

pub(super) async fn preview_campaign(
    user: CurrentUser,
    State(MessagingTenantScoped(tenant_scoped)): State<MessagingTenantScoped>,
    State(publisher): State<SharedPublisher>,
    Json(input): Json<CampaignIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.create")
        .or_else(|_| require_perm(&user, "messaging.campaign.send"))?;
    let req = into_request(input)?;
    require_audience_scope(&user, &req.audience)?;
    let preview = publisher
        .preview_campaign(&user_ctx(&user, tenant_scoped)?, &req)
        .await
        .map_err(map_api)?;
    Ok(Json(json!({
        "data": {
            "count": preview.count,
            "sample": preview.sample,
        }
    })))
}

/// Drafts are owned by their creator; cross-operator edits need `audience_all`.
pub(super) async fn require_draft_owner(
    user: &CurrentUser,
    store: &SharedCampaigns,
    draft_id: Option<&str>,
) -> Result<(), WebError> {
    let Some(draft_id) = draft_id else {
        return Ok(());
    };
    let Some(draft) = store
        .get_campaign(draft_id)
        .await
        .map_err(WebError::Internal)?
    else {
        return Ok(());
    };
    if draft.created_by.as_deref() == Some(user.user.id.as_str())
        || has_perm(user, "messaging.campaign.audience_all")
    {
        Ok(())
    } else {
        Err(WebError::Forbidden(
            "draft belongs to another operator".into(),
        ))
    }
}

pub(super) async fn save_draft(
    user: CurrentUser,
    State(MessagingTenantScoped(tenant_scoped)): State<MessagingTenantScoped>,
    State(store): State<SharedCampaigns>,
    State(publisher): State<SharedPublisher>,
    Json(input): Json<CampaignIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.create")?;
    require_draft_owner(&user, &store, input.draft_id.as_deref()).await?;
    let req = into_request(input)?;
    require_audience_scope(&user, &req.audience)?;
    let id = publisher
        .save_draft(&user_ctx(&user, tenant_scoped)?, req)
        .await
        .map_err(map_api)?;
    Ok(Json(json!({ "data": { "id": id, "status": "draft" } })))
}

pub(super) async fn send_campaign(
    user: CurrentUser,
    headers: HeaderMap,
    State(MessagingTenantScoped(tenant_scoped)): State<MessagingTenantScoped>,
    State(store): State<SharedCampaigns>,
    State(publisher): State<SharedPublisher>,
    State(audit): State<SharedAudit>,
    Json(input): Json<CampaignIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.send")?;
    require_draft_owner(&user, &store, input.draft_id.as_deref()).await?;
    let key = client_idempotency_key(&headers, input.idempotency_key.as_deref())?;
    let req = into_request(input)?;
    require_audience_scope(&user, &req.audience)?;
    let id = publisher
        .publish_campaign(&user_ctx(&user, tenant_scoped)?, &key, req)
        .await
        .map_err(map_api)?;
    let _ = audit
        .append(AuditEntry::new(
            Some(user.user.id.clone()),
            "messaging.campaigns",
            Some(id.clone()),
            "send",
            None,
            Some(json!({ "id": id })),
        ))
        .await;
    Ok(Json(json!({ "data": { "id": id } })))
}

pub(super) async fn cancel_campaign(
    user: CurrentUser,
    Path(id): Path<String>,
    State(MessagingTenantScoped(tenant_scoped)): State<MessagingTenantScoped>,
    State(store): State<SharedCampaigns>,
    State(publisher): State<SharedPublisher>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.send")
        .or_else(|_| require_perm(&user, "messaging.campaign.create"))?;
    if let Some(campaign) = store.get_campaign(&id).await.map_err(WebError::Internal)? {
        if !campaign_visible(&campaign, &user) {
            return Err(WebError::NotFound);
        }
        if campaign.created_by.as_deref() != Some(user.user.id.as_str())
            && !has_perm(&user, "messaging.campaign.audience_all")
        {
            return Err(WebError::Forbidden(
                "campaign belongs to another operator".into(),
            ));
        }
    }
    publisher
        .cancel_campaign(&user_ctx(&user, tenant_scoped)?, &id)
        .await
        .map_err(map_api)?;
    let _ = audit
        .append(AuditEntry::new(
            Some(user.user.id.clone()),
            "messaging.campaigns",
            Some(id.clone()),
            "cancel",
            Some(json!({ "id": id })),
            Some(json!({ "status": "cancelled" })),
        ))
        .await;
    Ok(Json(
        json!({ "ok": true, "data": { "id": id, "status": "cancelled" } }),
    ))
}

pub(super) async fn list_campaigns(
    user: CurrentUser,
    State(store): State<SharedCampaigns>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.read")?;
    let (start, limit) = parse_page(&params)?;
    let mut filter = CampaignListFilter::page(start, limit);
    filter.tenant_id = actor_tenant(&user);
    if let Some(status) = params.get("status") {
        filter = filter.with_status(status);
    }
    if let Some(q) = params.get("q") {
        filter = filter.with_search(q);
    }
    let (rows, total) = store
        .list_campaigns(filter)
        .await
        .map_err(WebError::Internal)?;
    let ids: Vec<String> = rows.iter().map(|row| row.id.clone()).collect();
    let stats = store
        .delivery_stats_for(&ids)
        .await
        .map_err(WebError::Internal)?;
    let data: Vec<Value> = rows
        .iter()
        .map(|row| {
            let mut value = serde_json::to_value(row).unwrap_or_else(|_| json!({}));
            if let Some(object) = value.as_object_mut() {
                let per_campaign = stats.get(&row.id).copied().unwrap_or_default();
                object.insert(
                    "stats".into(),
                    serde_json::to_value(per_campaign).unwrap_or(Value::Null),
                );
            }
            value
        })
        .collect();
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(super) async fn get_campaign(
    user: CurrentUser,
    Path(id): Path<String>,
    State(store): State<SharedCampaigns>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.read")?;
    let row = store
        .get_campaign(&id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if !campaign_visible(&row, &user) {
        return Err(WebError::NotFound);
    }
    let stats = store
        .delivery_stats(actor_tenant(&user).as_deref(), Some(&id))
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "data": row,
        "stats": stats,
        "progress": stats.progress_json(),
        "truth": stats.truth(),
    })))
}
