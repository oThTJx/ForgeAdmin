use super::*;

pub(super) async fn list_suppressions(
    user: CurrentUser,
    State(store): State<SharedSuppressions>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.suppression.manage")
        .or_else(|_| require_perm(&user, "messaging.campaign.read"))?;
    let (start, limit) = parse_page(&params)?;
    let tenant = recipient_tenant(&user)?;
    let (rows, total) = store
        .list(&tenant, start, limit)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": rows, "total": total })))
}

pub(super) async fn add_suppression(
    user: CurrentUser,
    State(store): State<SharedSuppressions>,
    State(audit): State<SharedAudit>,
    Json(input): Json<SuppressIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.suppression.manage")?;
    let channel = input.channel.trim().to_ascii_lowercase();
    if !matches!(channel.as_str(), "email" | "sms") {
        return Err(WebError::BadRequest("channel must be email or sms".into()));
    }
    let address = input.address.trim().to_string();
    if address.is_empty() {
        return Err(WebError::BadRequest("address required".into()));
    }
    let id = new_suppression_id();
    let row = SuppressionRecord {
        id: id.clone(),
        tenant_id: recipient_tenant(&user)?,
        channel: channel.clone(),
        address: address.clone(),
        reason: input.reason,
        created_by: Some(user.user.id.clone()),
        created_at_unix: unix_now(),
        source: "admin".into(),
    };
    store.add(row.clone()).await.map_err(WebError::Internal)?;
    let _ = audit
        .append(AuditEntry::new(
            Some(user.user.id.clone()),
            "messaging.suppressions",
            Some(id.clone()),
            "create",
            None,
            Some(json!({
                "channel": channel,
                "address": address,
                "reason": row.reason,
            })),
        ))
        .await;
    Ok(Json(json!({ "data": row })))
}

pub(super) async fn remove_suppression(
    user: CurrentUser,
    Path(id): Path<String>,
    State(store): State<SharedSuppressions>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.suppression.manage")?;
    let removed = store
        .remove(&recipient_tenant(&user)?, &id)
        .await
        .map_err(WebError::Internal)?;
    if !removed {
        return Err(WebError::NotFound);
    }
    let _ = audit
        .append(AuditEntry::new(
            Some(user.user.id.clone()),
            "messaging.suppressions",
            Some(id.clone()),
            "delete",
            Some(json!({ "id": id })),
            None,
        ))
        .await;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn revoke_optout(
    user: CurrentUser,
    State(optouts): State<Arc<dyn OptoutStore>>,
    Path((user_id, channel)): Path<(String, String)>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.optout.manage")?;
    let channel = match channel.as_str() {
        "email" => Channel::Email,
        "sms" => Channel::Sms,
        other => {
            return Err(WebError::BadRequest(format!(
                "unknown channel '{other}' (expected email|sms)"
            )))
        }
    };
    let removed = optouts
        .revoke(
            &recipient_tenant(&user)?,
            RecipientKind::Operator,
            &user_id,
            channel,
        )
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true, "removed": removed })))
}
