//! Notification center routes (caller-scoped inbox).

use super::{SharedNotifications, LIST_PAGE};
use crate::notifications::NotificationRecord;
use forge_auth::{unix_now, CurrentUser};
use forge_web::{Inject, Json, Query, WebError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) async fn list(
    user: CurrentUser,
    Inject(store): Inject<SharedNotifications>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    let page = crate::paging::parse(&params, LIST_PAGE);
    let unread_only = matches!(params.get("unread").map(String::as_str), Some("1" | "true"));
    let (rows, total, unread) = store
        .page(&user.user.id, page.start, page.limit, unread_only)
        .await
        .map_err(WebError::Internal)?;
    let data: Vec<NotificationRecord> = rows;
    Ok(Json(
        json!({ "data": data, "total": total, "unread": unread }),
    ))
}

#[derive(Deserialize)]
pub(super) struct ReadIn {
    ids: Vec<String>,
}

pub(super) async fn mark_read(
    user: CurrentUser,
    Inject(store): Inject<SharedNotifications>,
    Json(input): Json<ReadIn>,
) -> Result<Json<Value>, WebError> {
    let updated = store
        .mark_read(&user.user.id, &input.ids, unix_now())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "updated": updated })))
}

pub(super) async fn read_all(
    user: CurrentUser,
    Inject(store): Inject<SharedNotifications>,
) -> Result<Json<Value>, WebError> {
    let updated = store
        .mark_all_read(&user.user.id, unix_now())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "updated": updated })))
}
