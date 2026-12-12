//! C-end message center + preference routes (ADR-029 / design §5.4).

use crate::inbox::{effective_category, InboxFilter};
use crate::preferences::{validate_preference_set, PreferenceStore};
use crate::routes::SharedInbox;
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_auth::MemberPrincipal;
use forge_module_messaging_api::{
    Channel, MessageCategory, PreferenceState, Recipient,
};
use forge_web_axum::{MemberRouterContribution, RouteCatalog, WebError};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub type SharedPreferences = Arc<dyn PreferenceStore>;

#[derive(Clone)]
pub struct MessagingMemberState {
    pub inbox: SharedInbox,
    pub preferences: SharedPreferences,
}

macro_rules! member_msg_from_ref {
    ($field:ident, $ty:ty) => {
        impl axum::extract::FromRef<MessagingMemberState> for $ty {
            fn from_ref(state: &MessagingMemberState) -> Self {
                state.$field.clone()
            }
        }
    };
}
member_msg_from_ref!(inbox, SharedInbox);
member_msg_from_ref!(preferences, SharedPreferences);

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn recipient(principal: &MemberPrincipal) -> Recipient {
    Recipient::member(&principal.member_id)
}

fn category_visible(test_only: bool, category: &str) -> bool {
    if !test_only {
        return true;
    }
    matches!(effective_category(category), "system" | "security")
}

fn parse_page(params: &BTreeMap<String, String>) -> (u64, u64) {
    let start = params
        .get("_start")
        .or_else(|| params.get("start"))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0u64);
    let limit = params
        .get("_limit")
        .or_else(|| params.get("limit"))
        .or_else(|| params.get("pageSize"))
        .and_then(|s| s.parse().ok())
        .unwrap_or(20u64)
        .clamp(1, 100);
    (start, limit)
}

async fn list_messages(
    principal: MemberPrincipal,
    State(store): State<SharedInbox>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    let recipient = recipient(&principal);
    let unread_only = matches!(
        params.get("unread_only").or_else(|| params.get("unread")).map(String::as_str),
        Some("1" | "true")
    );

    if let Some(cursor_raw) = params.get("cursor").or_else(|| params.get("after_seq")) {
        let after_seq: i64 = cursor_raw
            .parse()
            .map_err(|_| WebError::BadRequest("cursor must be an integer".into()))?;
        let (_, limit) = parse_page(&params);
        let mut rows = store
            .list_since(&recipient, Some(after_seq), limit as u32)
            .await
            .map_err(WebError::Internal)?;
        rows.retain(|r| category_visible(principal.test_only, &r.category));
        if let Some(category) = params.get("category") {
            rows.retain(|r| effective_category(&r.category) == category.as_str());
        }
        let unread = store
            .page(&recipient, InboxFilter::page(0, 1))
            .await
            .map(|(_, _, u)| u)
            .map_err(WebError::Internal)?;
        let categories = store
            .category_counts(&recipient)
            .await
            .map_err(WebError::Internal)?;
        let categories: Vec<_> = categories
            .into_iter()
            .filter(|c| category_visible(principal.test_only, &c.category))
            .collect();
        let total = rows.len() as u64;
        let data: Vec<_> = rows.into_iter().map(|r| r.into_message()).collect();
        return Ok(Json(json!({
            "data": data,
            "total": total,
            "unread": unread,
            "categories": categories,
        })));
    }

    let (start, limit) = parse_page(&params);
    let mut filter = InboxFilter {
        unread_only,
        ..InboxFilter::page(start, limit)
    };
    if let Some(category) = params.get("category") {
        if !category_visible(principal.test_only, category) {
            let categories = store
                .category_counts(&recipient)
                .await
                .map_err(WebError::Internal)?;
            let categories: Vec<_> = categories
                .into_iter()
                .filter(|c| category_visible(principal.test_only, &c.category))
                .collect();
            return Ok(Json(json!({
                "data": [],
                "total": 0,
                "unread": 0,
                "categories": categories,
            })));
        }
        filter = filter.with_category(category);
    }
    if let Some(q) = params.get("q") {
        filter = filter.with_search(q);
    }
    let (mut rows, mut total, unread) = store
        .page(&recipient, filter)
        .await
        .map_err(WebError::Internal)?;
    if principal.test_only && params.get("category").is_none() {
        rows.retain(|r| category_visible(true, &r.category));
        total = rows.len() as u64;
    }
    let categories = store
        .category_counts(&recipient)
        .await
        .map_err(WebError::Internal)?;
    let categories: Vec<_> = categories
        .into_iter()
        .filter(|c| category_visible(principal.test_only, &c.category))
        .collect();
    let data: Vec<_> = rows.into_iter().map(|r| r.into_message()).collect();
    Ok(Json(json!({
        "data": data,
        "total": total,
        "unread": unread,
        "categories": categories,
    })))
}

async fn get_message(
    principal: MemberPrincipal,
    State(store): State<SharedInbox>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let recipient = recipient(&principal);
    let row = store
        .get(&recipient, &id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if !category_visible(principal.test_only, &row.category) {
        return Err(WebError::NotFound);
    }
    Ok(Json(json!({ "data": row.into_message() })))
}

#[derive(Deserialize)]
struct ReadIn {
    ids: Vec<String>,
}

async fn mark_read(
    principal: MemberPrincipal,
    State(store): State<SharedInbox>,
    Json(body): Json<ReadIn>,
) -> Result<Json<Value>, WebError> {
    let updated = store
        .mark_read(&recipient(&principal), &body.ids, unix_now())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "updated": updated })))
}

async fn mark_all_read(
    principal: MemberPrincipal,
    State(store): State<SharedInbox>,
) -> Result<Json<Value>, WebError> {
    let updated = store
        .mark_all_read(&recipient(&principal), unix_now())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "updated": updated })))
}

async fn unread_count(
    principal: MemberPrincipal,
    State(store): State<SharedInbox>,
) -> Result<Json<Value>, WebError> {
    let counts = store
        .unread_counts(&recipient(&principal))
        .await
        .map_err(WebError::Internal)?;
    let unread: u64 = counts
        .iter()
        .filter(|c| category_visible(principal.test_only, &c.category))
        .map(|c| c.unread)
        .sum();
    Ok(Json(json!({ "unread": unread, "categories": counts })))
}

async fn get_preferences(
    principal: MemberPrincipal,
    State(prefs): State<SharedPreferences>,
) -> Result<Json<Value>, WebError> {
    let rows = prefs
        .list(&recipient(&principal))
        .await
        .map_err(WebError::Internal)?;
    let data: Vec<_> = rows
        .into_iter()
        .map(|r| {
            json!({
                "category": r.category,
                "channel": r.channel,
                "state": match r.state {
                    PreferenceState::Allowed => "allowed",
                    PreferenceState::Denied => "denied",
                },
                "updated_at": r.updated_at,
            })
        })
        .collect();
    Ok(Json(json!({ "data": data })))
}

#[derive(Deserialize)]
struct PreferencePut {
    category: String,
    channel: String,
    state: String,
}

async fn put_preference(
    principal: MemberPrincipal,
    State(prefs): State<SharedPreferences>,
    Json(body): Json<PreferencePut>,
) -> Result<Json<Value>, WebError> {
    let category = match body.category.as_str() {
        "system" => MessageCategory::System,
        "security" => MessageCategory::Security,
        "ops" => MessageCategory::Ops,
        "biz" => MessageCategory::Biz,
        "announce" => MessageCategory::Announce,
        other => {
            return Err(WebError::BadRequest(format!(
                "unknown category '{other}'"
            )))
        }
    };
    let channel = match body.channel.as_str() {
        "in_app" => Channel::InApp,
        "email" => Channel::Email,
        "sms" => Channel::Sms,
        other => {
            return Err(WebError::BadRequest(format!(
                "unknown channel '{other}'"
            )))
        }
    };
    let state = match body.state.as_str() {
        "allowed" => PreferenceState::Allowed,
        "denied" => PreferenceState::Denied,
        other => {
            return Err(WebError::BadRequest(format!("unknown state '{other}'")))
        }
    };
    validate_preference_set(category, state).map_err(WebError::Unprocessable)?;
    prefs
        .set(
            &recipient(&principal),
            category,
            channel,
            state,
            unix_now(),
        )
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true })))
}

/// Member message-center routes (host mounts behind `member_session_required`).
pub fn member_routes(state: MessagingMemberState) -> MemberRouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/member/messages")
        .route(Method::GET, "/member/messages/{id}")
        .route(Method::POST, "/member/messages/read")
        .route(Method::POST, "/member/messages/read-all")
        .route(Method::GET, "/member/messages/unread-count")
        .route(Method::GET, "/member/messaging/preferences")
        .route(Method::PUT, "/member/messaging/preferences");
    let router = Router::new()
        .route("/member/messages", get(list_messages))
        .route("/member/messages/read", post(mark_read))
        .route("/member/messages/read-all", post(mark_all_read))
        .route("/member/messages/unread-count", get(unread_count))
        .route("/member/messages/{id}", get(get_message))
        .route(
            "/member/messaging/preferences",
            get(get_preferences).put(put_preference),
        )
        .with_state(state);
    MemberRouterContribution::new(router, catalog)
}
