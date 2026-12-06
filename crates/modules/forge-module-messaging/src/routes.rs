//! Inbox + campaign HTTP routes.

use crate::campaign::CampaignStore;
use crate::inbox::InboxStore;
use crate::suppress::{new_suppression_id, SuppressionRecord, SuppressionStore};
use forge_admin_runtime::{AuditEntry, SharedAudit};
use forge_auth::{unix_now, CurrentUser};
use forge_kernel::core::{permissions_grant, ActorKind, IdempotencyKey, Identity, ModuleContext};
use forge_module_messaging_api::{
    Audience, CampaignRequest, Channel, MessagePublisher, NotifyRequest,
};
use forge_web::{
    HandlerFn, HandlerFnBody, Headers, Inject, Json, Path, Query, ResponseBody, Router, WebError,
    WebResponse,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

pub type SharedInbox = Arc<dyn InboxStore>;
pub type SharedCampaigns = Arc<dyn CampaignStore>;
pub type SharedPublisher = Arc<dyn MessagePublisher>;
pub type SharedSuppressions = Arc<dyn SuppressionStore>;

const LIST_PAGE: u64 = 20;
const IDEMPOTENCY_HEADER: &str = "idempotency-key";

fn require_perm(user: &CurrentUser, code: &str) -> Result<(), WebError> {
    if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
    {
        Ok(())
    } else {
        Err(WebError::Forbidden("missing permission".into()))
    }
}

fn has_perm(user: &CurrentUser, code: &str) -> bool {
    permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
}

/// Enforce `messaging.campaign.scope.dept|all` for broad audiences.
pub fn require_audience_scope(user: &CurrentUser, audience: &Audience) -> Result<(), WebError> {
    match audience {
        Audience::All => require_perm(user, "messaging.campaign.scope.all"),
        Audience::Depts { .. } => {
            if has_perm(user, "messaging.campaign.scope.all")
                || has_perm(user, "messaging.campaign.scope.dept")
            {
                Ok(())
            } else {
                Err(WebError::Forbidden(
                    "missing messaging.campaign.scope.dept or scope.all".into(),
                ))
            }
        }
        Audience::Users { .. } | Audience::Roles { .. } => Ok(()),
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

fn client_idempotency_key(
    headers: &Headers,
    body_key: Option<&str>,
) -> Result<IdempotencyKey, WebError> {
    let from_header = headers
        .0
        .get(IDEMPOTENCY_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw = from_header
        .or_else(|| body_key.map(str::trim).filter(|s| !s.is_empty()))
        .ok_or_else(|| {
            WebError::BadRequest("Idempotency-Key header (or body.idempotency_key) required".into())
        })?;
    IdempotencyKey::new(raw.to_string()).map_err(|e| WebError::BadRequest(e.to_string()))
}

fn map_api(err: forge_module_messaging_api::ApiError) -> WebError {
    use forge_module_messaging_api::ApiError;
    match err {
        ApiError::Forbidden => WebError::Forbidden("forbidden".into()),
        ApiError::NotFound => WebError::NotFound,
        ApiError::Invalid(m) => WebError::BadRequest(m),
        ApiError::Conflict(m) => WebError::Conflict(m),
        ApiError::Internal(m) => WebError::Internal(m),
    }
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

async fn mark_unread(
    user: CurrentUser,
    Inject(store): Inject<SharedInbox>,
    Json(input): Json<ReadIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    let updated = store
        .mark_unread(&user.user.id, &input.ids)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "updated": updated })))
}

#[derive(Deserialize)]
struct AssignIn {
    ids: Vec<String>,
    user_id: String,
}

async fn assign_inbox(
    user: CurrentUser,
    Inject(store): Inject<SharedInbox>,
    Json(input): Json<AssignIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    if input.user_id.trim().is_empty() {
        return Err(WebError::BadRequest("user_id required".into()));
    }
    if input.ids.is_empty() {
        return Err(WebError::BadRequest("ids required".into()));
    }
    let updated = store
        .assign(&user.user.id, &input.ids, input.user_id.trim())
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
    #[serde(default)]
    draft_id: Option<String>,
    #[serde(default)]
    idempotency_key: Option<String>,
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

fn into_request(input: CampaignIn) -> CampaignRequest {
    let channels = {
        let ch = parse_channels(&input.channels);
        if ch.is_empty() {
            vec![Channel::InApp]
        } else {
            ch
        }
    };
    CampaignRequest {
        title: input.title,
        body: input.body,
        level: input.level,
        link: input.link,
        audience: input.audience.into(),
        channels,
        draft_id: input.draft_id,
    }
}

async fn preview_campaign(
    user: CurrentUser,
    Inject(publisher): Inject<SharedPublisher>,
    Json(input): Json<CampaignIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.create")
        .or_else(|_| require_perm(&user, "messaging.campaign.send"))?;
    let req = into_request(input);
    require_audience_scope(&user, &req.audience)?;
    let preview = publisher
        .preview_campaign(&user_ctx(&user), &req)
        .await
        .map_err(map_api)?;
    Ok(Json(json!({
        "data": {
            "count": preview.count,
            "sample": preview.sample,
        }
    })))
}

async fn save_draft(
    user: CurrentUser,
    Inject(publisher): Inject<SharedPublisher>,
    Json(input): Json<CampaignIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.create")?;
    let req = into_request(input);
    require_audience_scope(&user, &req.audience)?;
    let id = publisher
        .save_draft(&user_ctx(&user), req)
        .await
        .map_err(map_api)?;
    Ok(Json(json!({ "data": { "id": id, "status": "draft" } })))
}

async fn send_campaign(
    user: CurrentUser,
    headers: Headers,
    Inject(publisher): Inject<SharedPublisher>,
    Json(input): Json<CampaignIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.send")?;
    let key = client_idempotency_key(&headers, input.idempotency_key.as_deref())?;
    let req = into_request(input);
    require_audience_scope(&user, &req.audience)?;
    let id = publisher
        .publish_campaign(&user_ctx(&user), &key, req)
        .await
        .map_err(map_api)?;
    Ok(Json(json!({ "data": { "id": id } })))
}

async fn cancel_campaign(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(publisher): Inject<SharedPublisher>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.send")
        .or_else(|_| require_perm(&user, "messaging.campaign.create"))?;
    publisher
        .cancel_campaign(&user_ctx(&user), &id)
        .await
        .map_err(map_api)?;
    Ok(Json(json!({ "ok": true, "data": { "id": id, "status": "cancelled" } })))
}

async fn list_suppressions(
    user: CurrentUser,
    Inject(store): Inject<SharedSuppressions>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.suppression.manage")
        .or_else(|_| require_perm(&user, "messaging.campaign.read"))?;
    let (start, limit) = parse_page(&params);
    let (rows, total) = store
        .list(start, limit)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": rows, "total": total })))
}

#[derive(Deserialize)]
struct SuppressIn {
    channel: String,
    address: String,
    reason: Option<String>,
}

async fn add_suppression(
    user: CurrentUser,
    Inject(store): Inject<SharedSuppressions>,
    Inject(audit): Inject<SharedAudit>,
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
        channel: channel.clone(),
        address: address.clone(),
        reason: input.reason,
        created_by: Some(user.user.id.clone()),
        created_at_unix: unix_now(),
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

async fn remove_suppression(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(store): Inject<SharedSuppressions>,
    Inject(audit): Inject<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.suppression.manage")?;
    let removed = store.remove(&id).await.map_err(WebError::Internal)?;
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

async fn channel_capabilities(
    user: CurrentUser,
    Inject(publisher): Inject<SharedPublisher>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.read")
        .or_else(|_| require_perm(&user, "messaging.campaign.send"))
        .or_else(|_| require_perm(&user, "messaging.campaign.create"))?;
    let caps = publisher.channel_capabilities();
    Ok(Json(json!({ "data": caps })))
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

fn csv_escape(raw: &str) -> String {
    if raw.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw.to_string()
    }
}

fn deliveries_to_csv(rows: &[crate::campaign::DeliveryRecord]) -> String {
    let mut out = String::from(
        "id,campaign_id,user_id,channel,address,status,error,attempts,updated_at_unix\n",
    );
    for row in rows {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{}\n",
            csv_escape(&row.id),
            csv_escape(row.campaign_id.as_deref().unwrap_or("")),
            csv_escape(&row.user_id),
            csv_escape(&row.channel),
            csv_escape(row.address.as_deref().unwrap_or("")),
            csv_escape(&row.status),
            csv_escape(row.error.as_deref().unwrap_or("")),
            row.attempts,
            row.updated_at_unix,
        ));
    }
    out
}

async fn export_deliveries(
    user: CurrentUser,
    Inject(store): Inject<SharedCampaigns>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<WebResponse, WebError> {
    require_perm(&user, "messaging.delivery.read")?;
    let campaign_id = params.get("campaign_id").map(String::as_str);
    let (rows, _) = store
        .list_deliveries(campaign_id, 0, 10_000)
        .await
        .map_err(WebError::Internal)?;
    let csv = deliveries_to_csv(&rows);
    let mut headers = http::HeaderMap::new();
    headers.insert(
        http::header::CONTENT_TYPE,
        http::HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    headers.insert(
        http::header::CONTENT_DISPOSITION,
        http::HeaderValue::from_static("attachment; filename=\"deliveries.csv\""),
    );
    Ok(WebResponse {
        status: http::StatusCode::OK,
        headers,
        body: ResponseBody::Bytes(bytes::Bytes::from(csv)),
    })
}

/// Test/helper: notify a single user (requires campaign.send for now).
async fn notify_user(
    user: CurrentUser,
    headers: Headers,
    Inject(publisher): Inject<SharedPublisher>,
    Json(input): Json<NotifyRequest>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.send")?;
    let key = match client_idempotency_key(&headers, None) {
        Ok(k) => k,
        Err(_) => IdempotencyKey::new(format!("notify:{}:{}", input.user_id, Uuid::new_v4()))
            .map_err(|e| WebError::BadRequest(e.to_string()))?,
    };
    let id = publisher
        .notify_user(&user_ctx(&user), &key, input)
        .await
        .map_err(map_api)?;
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
            "/admin/messaging/inbox/unread",
            HandlerFnBody::new(mark_unread),
        )
        .post(
            "/admin/messaging/inbox/assign",
            HandlerFnBody::new(assign_inbox),
        )
        .post(
            "/admin/messaging/inbox/read-all",
            HandlerFn::new(read_all),
        )
        .get(
            "/admin/messaging/channels",
            HandlerFn::new(channel_capabilities),
        )
        .get(
            "/admin/messaging/suppressions",
            HandlerFn::new(list_suppressions),
        )
        .post(
            "/admin/messaging/suppressions",
            HandlerFnBody::new(add_suppression),
        )
        .post(
            "/admin/messaging/suppressions/{id}/delete",
            HandlerFn::new(remove_suppression),
        )
        .get(
            "/admin/messaging/campaigns",
            HandlerFn::new(list_campaigns),
        )
        .post(
            "/admin/messaging/campaigns",
            HandlerFnBody::new(save_draft),
        )
        .get(
            "/admin/messaging/campaigns/{id}",
            HandlerFn::new(get_campaign),
        )
        .post(
            "/admin/messaging/campaigns/preview",
            HandlerFnBody::new(preview_campaign),
        )
        .post(
            "/admin/messaging/campaigns/send",
            HandlerFnBody::new(send_campaign),
        )
        .post(
            "/admin/messaging/campaigns/{id}/cancel",
            HandlerFn::new(cancel_campaign),
        )
        .get(
            "/admin/messaging/deliveries",
            HandlerFn::new(list_deliveries),
        )
        .get(
            "/admin/messaging/deliveries/export",
            HandlerFn::new(export_deliveries),
        )
        .post(
            "/admin/messaging/notify",
            HandlerFnBody::new(notify_user),
        )
}
