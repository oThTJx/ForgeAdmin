use super::*;

pub(super) async fn list_inbox(
    user: CurrentUser,
    State(store): State<SharedInbox>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    let recipient = operator_recipient(&user)?;
    if let Some(after_raw) = params.get("after_seq") {
        let after_seq: i64 = after_raw
            .parse()
            .map_err(|_| WebError::BadRequest("after_seq must be an integer".into()))?;
        let (_, limit) = parse_page(&params)?;
        let rows = store
            .list_since(&recipient, Some(after_seq), limit as u32)
            .await
            .map_err(WebError::Internal)?;
        let unread = store
            .page(&recipient, InboxFilter::page(0, 1))
            .await
            .map(|(_, _, unread)| unread)
            .map_err(WebError::Internal)?;
        let categories = store
            .unread_counts(&recipient)
            .await
            .map_err(WebError::Internal)?;
        let data: Vec<_> = rows.into_iter().map(|r| r.into_message()).collect();
        let total = data.len() as u64;
        return Ok(Json(json!({
            "data": data,
            "total": total,
            "unread": unread,
            "categories": categories,
        })));
    }
    let (start, limit) = parse_page(&params)?;
    let unread_only = matches!(params.get("unread").map(String::as_str), Some("1" | "true"));
    let mut filter = InboxFilter {
        unread_only,
        ..InboxFilter::page(start, limit)
    };
    if let Some(category) = params.get("category") {
        filter = filter.with_category(category);
    }
    if let Some(q) = params.get("q") {
        filter = filter.with_search(q);
    }
    let (rows, total, unread) = store
        .page(&recipient, filter)
        .await
        .map_err(WebError::Internal)?;
    let categories = store
        .unread_counts(&recipient)
        .await
        .map_err(WebError::Internal)?;
    let data: Vec<_> = rows.into_iter().map(|r| r.into_message()).collect();
    Ok(Json(
        json!({ "data": data, "total": total, "unread": unread, "categories": categories }),
    ))
}

pub(super) async fn delete_inbox(
    user: CurrentUser,
    State(store): State<SharedInbox>,
    Json(input): Json<ReadIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.manage")?;
    if input.ids.is_empty() {
        return Err(WebError::BadRequest("ids required".into()));
    }
    let deleted = store
        .delete(&operator_recipient(&user)?, &input.ids)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "deleted": deleted })))
}

pub(super) async fn clear_read_inbox(
    user: CurrentUser,
    State(store): State<SharedInbox>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.manage")?;
    let deleted = store
        .clear_read(&operator_recipient(&user)?)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "deleted": deleted })))
}

pub(super) async fn mark_read(
    user: CurrentUser,
    State(store): State<SharedInbox>,
    Json(input): Json<ReadIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    let updated = store
        .mark_read(&operator_recipient(&user)?, &input.ids, unix_now())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "updated": updated })))
}

pub(super) async fn mark_unread(
    user: CurrentUser,
    State(store): State<SharedInbox>,
    Json(input): Json<ReadIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    let updated = store
        .mark_unread(&operator_recipient(&user)?, &input.ids)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "updated": updated })))
}

pub(super) async fn assign_inbox(
    user: CurrentUser,
    State(store): State<SharedInbox>,
    Json(input): Json<AssignIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    if input.user_id.trim().is_empty() {
        return Err(WebError::BadRequest("user_id required".into()));
    }
    if input.ids.is_empty() {
        return Err(WebError::BadRequest("ids required".into()));
    }
    let from = operator_recipient(&user)?;
    let to = Recipient {
        kind: forge_module_messaging_api::RecipientKind::Operator,
        id: input.user_id.trim().into(),
        data_scope: from.data_scope,
        tenant_id: from.tenant_id.clone(),
    };
    let updated = store
        .assign(&from, &input.ids, &to)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "updated": updated })))
}

pub(super) async fn read_all(
    user: CurrentUser,
    State(store): State<SharedInbox>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    let updated = store
        .mark_all_read(&operator_recipient(&user)?, unix_now())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "updated": updated })))
}
