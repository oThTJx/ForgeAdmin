//! Inbox + campaign HTTP routes.

use crate::campaign::CampaignStore;
use crate::inbox::InboxStore;
use forge_auth::{unix_now, CurrentUser};
use forge_kernel::core::{permissions_grant, ActorKind, IdempotencyKey, Identity, ModuleContext};
use forge_module_messaging_api::{
    Audience, CampaignRequest, Channel, MessagePublisher, NotifyRequest,
};
use forge_web::{HandlerFn, HandlerFnBody, Inject, Json, Path, Query, Router, WebError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

pub type SharedInbox = Arc<dyn InboxStore>;
pub type SharedCampaigns = Arc<dyn CampaignStore>;
pub type SharedPublisher = Arc<dyn MessagePublisher>;

const LIST_PAGE: u64 = 20;

fn require_perm(user: &CurrentUser, code: &str) -> Result<(), WebError> {
    if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
    {
        Ok(())
    } else {
        Err(WebError::Forbidden("missing permission".into()))
    }
}

fn user_ctx(user: &CurrentUser) -> ModuleContext {
    ModuleContext {
        identity: Identity {
            user_id: Some(user.user.id.clone()),
            entry: user.identity.entry.clone(),
            attrs: user.identity.attrs.clone(),
            perm_version: user.user.perm_version,
        },
        tenant: None,
        trace_id: Uuid::new_v4().to_string(),
        actor: ActorKind::User,
    }
}

fn parse_page(params: &BTreeMap<String, String>) -> (u64, u64) {
    let start = params
        .get("_start")
        .or_else(|| params.get("start"))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let limit = params
        .get("_limit")
        .or_else(|| params.get("limit"))
        .or_else(|| params.get("pageSize"))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(LIST_PAGE)
        .clamp(1, 100);
    (start, limit)
}

async fn list_inbox(
    user: CurrentUser,
    Inject(store): Inject<SharedInbox>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    let (start, limit) = parse_page(&params);
    let unread_only = matches!(params.get("unread").map(String::as_str), Some("1" | "true"));
    let (rows, total, unread) = store
        .page(&user.user.id, start, limit, unread_only)
        .await
        .map_err(WebError::Internal)?;
    let data: Vec<_> = rows.into_iter().map(|r| r.into_message()).collect();
    Ok(Json(json!({ "data": data, "total": total, "unread": unread })))
}

#[derive(Deserialize)]
struct ReadIn {
    ids: Vec<String>,
}

async fn mark_read(
    user: CurrentUser,
    Inject(store): Inject<SharedInbox>,
    Json(input): Json<ReadIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    let updated = store
        .mark_read(&user.user.id, &input.ids, unix_now())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "updated": updated })))
}

async fn read_all(
    user: CurrentUser,
    Inject(store): Inject<SharedInbox>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    let updated = store
        .mark_all_read(&user.user.id, unix_now())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "updated": updated })))
}

#[derive(Deserialize)]
struct CampaignIn {
    title: String,
    body: String,
    #[serde(default = "default_level")]
    level: String,
    link: Option<String>,
    #[serde(default)]
    audience: AudienceIn,
    #[serde(default)]
    channels: Vec<String>,
}

fn default_level() -> String {
    "info".into()
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum AudienceIn {
    All,
    Users { ids: Vec<String> },
    Roles { ids: Vec<String> },
    Depts { ids: Vec<String> },
}

impl Default for AudienceIn {
    fn default() -> Self {
        Self::All
    }
}

impl From<AudienceIn> for Audience {
    fn from(value: AudienceIn) -> Self {
        match value {
            AudienceIn::All => Audience::All,
            AudienceIn::Users { ids } => Audience::Users { ids },
            AudienceIn::Roles { ids } => Audience::Roles { ids },
            AudienceIn::Depts { ids } => Audience::Depts { ids },
        }
    }
}

fn parse_channels(raw: &[String]) -> Vec<Channel> {
    raw.iter()
        .filter_map(|s| match s.as_str() {
            "in_app" => Some(Channel::InApp),
            "email" => Some(Channel::Email),
            "sms" => Some(Channel::Sms),
            _ => None,
        })
        .collect()
}

async fn send_campaign(
    user: CurrentUser,
    Inject(publisher): Inject<SharedPublisher>,
    Json(input): Json<CampaignIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.send")?;
    let key = IdempotencyKey::new(format!("campaign:{}:{}", user.user.id, Uuid::new_v4()))
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    let req = CampaignRequest {
        title: input.title,
        body: input.body,
        level: input.level,
        link: input.link,
        audience: input.audience.into(),
        channels: {
            let ch = parse_channels(&input.channels);
            if ch.is_empty() {
                vec![Channel::InApp]
            } else {
                ch
            }
        },
    };
    let id = publisher
        .publish_campaign(&user_ctx(&user), &key, req)
        .await
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    Ok(Json(json!({ "data": { "id": id } })))
}

async fn list_campaigns(
    user: CurrentUser,
    Inject(store): Inject<SharedCampaigns>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.read")?;
    let (start, limit) = parse_page(&params);
    let (rows, total) = store
        .list_campaigns(start, limit)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": rows, "total": total })))
}

async fn get_campaign(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(store): Inject<SharedCampaigns>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.read")?;
    let row = store
        .get_campaign(&id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    Ok(Json(json!({ "data": row })))
}

async fn list_deliveries(
    user: CurrentUser,
    Inject(store): Inject<SharedCampaigns>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.delivery.read")?;
    let (start, limit) = parse_page(&params);
    let campaign_id = params.get("campaign_id").map(String::as_str);
    let (rows, total) = store
        .list_deliveries(campaign_id, start, limit)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": rows, "total": total })))
}

/// Test/helper: notify a single user (requires campaign.send for now).
async fn notify_user(
    user: CurrentUser,
    Inject(publisher): Inject<SharedPublisher>,
    Json(input): Json<NotifyRequest>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.send")?;
    let key = IdempotencyKey::new(format!("notify:{}:{}", input.user_id, Uuid::new_v4()))
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    let id = publisher
        .notify_user(&user_ctx(&user), &key, input)
        .await
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    Ok(Json(json!({ "data": { "id": id } })))
}

pub(crate) fn protected_routes() -> Router {
    Router::new()
        .get("/admin/messaging/inbox", HandlerFn::new(list_inbox))
        .post(
            "/admin/messaging/inbox/read",
            HandlerFnBody::new(mark_read),
        )
        .post(
            "/admin/messaging/inbox/read-all",
            HandlerFn::new(read_all),
        )
        .get(
            "/admin/messaging/campaigns",
            HandlerFn::new(list_campaigns),
        )
        .get(
            "/admin/messaging/campaigns/{id}",
            HandlerFn::new(get_campaign),
        )
        .post(
            "/admin/messaging/campaigns/send",
            HandlerFnBody::new(send_campaign),
        )
        .get(
            "/admin/messaging/deliveries",
            HandlerFn::new(list_deliveries),
        )
        .post(
            "/admin/messaging/notify",
            HandlerFnBody::new(notify_user),
        )
}

