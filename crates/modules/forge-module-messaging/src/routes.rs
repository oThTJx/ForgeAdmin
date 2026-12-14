//! Inbox + campaign HTTP routes.

use crate::campaign::{
    CampaignListFilter, CampaignRecord, CampaignStore, DeliveryListFilter, DeliveryRecord,
};
use crate::channels::{mask_delivery_address, mask_error};
use crate::inbox::{InboxFilter, InboxStore};
use crate::render::render_template;
use crate::suppress::{new_suppression_id, SuppressionRecord, SuppressionStore};
use crate::templates::{validate_template, TemplateStore};
use crate::unsubscribe::{OptoutStore, UnsubscribeSigner};
use axum::extract::{Path, Query, State};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_admin_runtime::{AuditEntry, SharedAudit};
use forge_auth::{
    has_permission as has_perm, require_permission as require_perm, unix_now, CurrentUser,
};
use forge_kernel::core::{ActorKind, IdempotencyKey, Identity, ModuleContext};
use forge_module_messaging_api::{
    Audience, CampaignRequest, Channel, MessageCategory, MessageLocale, MessagePublisher,
    NotifyRequest, Recipient, RecipientKind,
};
use forge_module_messaging_api::{EmailMessage, EmailTransport};
use forge_web_axum::{PublicRouterContribution, RouteCatalog, RouterContribution, WebError};
use http::{header, HeaderMap, Method, StatusCode};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use uuid::Uuid;

pub type SharedInbox = Arc<dyn InboxStore>;
pub type SharedCampaigns = Arc<dyn CampaignStore>;
pub type SharedPublisher = Arc<dyn MessagePublisher>;
pub type SharedSuppressions = Arc<dyn SuppressionStore>;

const LIST_PAGE: u64 = 20;
const IDEMPOTENCY_HEADER: &str = "idempotency-key";
/// Upper bound for one manual retry batch (keeps the request bounded).
const RETRY_BATCH_MAX: usize = 200;

/// Enforce `messaging.campaign.audience_all|audience_dept` for broad audiences.
pub fn require_audience_scope(user: &CurrentUser, audience: &Audience) -> Result<(), WebError> {
    match audience {
        Audience::All => require_perm(user, "messaging.campaign.audience_all"),
        Audience::Depts { .. } => {
            if has_perm(user, "messaging.campaign.audience_all")
                || has_perm(user, "messaging.campaign.audience_dept")
            {
                Ok(())
            } else {
                Err(WebError::Forbidden(
                    "missing messaging.campaign.audience_dept or audience_all".into(),
                ))
            }
        }
        Audience::Users { .. } | Audience::Roles { .. } => Ok(()),
    }
}

fn user_ctx(user: &CurrentUser, tenant_scoped: bool) -> Result<ModuleContext, WebError> {
    let raw = if has_perm(user, "*") {
        forge_kernel::core::attrs_tenant_context(&user.user.attrs)
    } else {
        forge_kernel::core::attrs_tenant(&user.user.attrs)
    };
    let tenant = match raw.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) => Some(
            forge_kernel::core::TenantId::new(value.to_string())
                .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?,
        ),
        None if tenant_scoped => return Err(WebError::Forbidden("tenant_required".into())),
        None => None,
    };
    Ok(ModuleContext {
        identity: Identity {
            user_id: Some(user.user.id.clone()),
            entry: user.identity.entry.clone(),
            attrs: user.identity.attrs.clone(),
            perm_version: user.user.perm_version,
        },
        tenant,
        trace_id: Uuid::new_v4().to_string(),
        actor: ActorKind::User,
    })
}

fn actor_tenant(user: &CurrentUser) -> Option<String> {
    let raw = if has_perm(user, "*") {
        forge_kernel::core::attrs_tenant_context(&user.user.attrs)
    } else {
        forge_kernel::core::attrs_tenant(&user.user.attrs)
    };
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn campaign_visible(campaign: &CampaignRecord, user: &CurrentUser) -> bool {
    actor_tenant(user).is_none_or(|tenant| {
        campaign
            .audience_json
            .get("_tenant")
            .and_then(Value::as_str)
            == Some(tenant.as_str())
    })
}

pub(crate) fn parse_page(params: &BTreeMap<String, String>) -> Result<(u64, u64), WebError> {
    let page = forge_admin_runtime::parse_page_request(params, LIST_PAGE, 100)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    Ok((page.offset(), page.page_size))
}

fn client_idempotency_key(
    headers: &HeaderMap,
    body_key: Option<&str>,
) -> Result<IdempotencyKey, WebError> {
    let from_header = headers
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
        ApiError::Unavailable(m) => WebError::Unavailable(m),
        ApiError::Internal(m) => WebError::Internal(m),
    }
}

async fn list_inbox(
    user: CurrentUser,
    State(store): State<SharedInbox>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    let recipient = Recipient::operator(&user.user.id);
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

async fn delete_inbox(
    user: CurrentUser,
    State(store): State<SharedInbox>,
    Json(input): Json<ReadIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.manage")?;
    if input.ids.is_empty() {
        return Err(WebError::BadRequest("ids required".into()));
    }
    let deleted = store
        .delete(&Recipient::operator(&user.user.id), &input.ids)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "deleted": deleted })))
}

async fn clear_read_inbox(
    user: CurrentUser,
    State(store): State<SharedInbox>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.manage")?;
    let deleted = store
        .clear_read(&Recipient::operator(&user.user.id))
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "deleted": deleted })))
}

#[derive(Deserialize)]
struct ReadIn {
    ids: Vec<String>,
}

async fn mark_read(
    user: CurrentUser,
    State(store): State<SharedInbox>,
    Json(input): Json<ReadIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    let updated = store
        .mark_read(&Recipient::operator(&user.user.id), &input.ids, unix_now())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "updated": updated })))
}

async fn mark_unread(
    user: CurrentUser,
    State(store): State<SharedInbox>,
    Json(input): Json<ReadIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    let updated = store
        .mark_unread(&Recipient::operator(&user.user.id), &input.ids)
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
    let updated = store
        .assign(
            &Recipient::operator(&user.user.id),
            &input.ids,
            &Recipient::operator(input.user_id.trim()),
        )
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "updated": updated })))
}

async fn read_all(
    user: CurrentUser,
    State(store): State<SharedInbox>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.inbox.read")?;
    let updated = store
        .mark_all_read(&Recipient::operator(&user.user.id), unix_now())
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
    category: Option<String>,
    #[serde(default)]
    audience: AudienceIn,
    #[serde(default)]
    channels: Vec<String>,
    #[serde(default)]
    draft_id: Option<String>,
    #[serde(default)]
    locale: Option<String>,
    #[serde(default)]
    sms_template_key: Option<String>,
    #[serde(default)]
    sms_params: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    idempotency_key: Option<String>,
}

fn default_level() -> String {
    "info".into()
}

#[derive(Default, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum AudienceIn {
    #[default]
    All,
    Users {
        ids: Vec<String>,
    },
    Roles {
        ids: Vec<String>,
    },
    Depts {
        ids: Vec<String>,
    },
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

fn parse_category(raw: Option<&str>) -> Result<Option<MessageCategory>, WebError> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(value) => match value {
            "system" => Ok(Some(MessageCategory::System)),
            "security" => Ok(Some(MessageCategory::Security)),
            "ops" => Ok(Some(MessageCategory::Ops)),
            "biz" => Ok(Some(MessageCategory::Biz)),
            "announce" => Ok(Some(MessageCategory::Announce)),
            other => Err(WebError::BadRequest(format!("unknown category {other}"))),
        },
    }
}

fn into_request(input: CampaignIn) -> Result<CampaignRequest, WebError> {
    let channels = {
        let ch = parse_channels(&input.channels);
        if ch.is_empty() {
            vec![Channel::InApp]
        } else {
            ch
        }
    };
    let category = parse_category(input.category.as_deref())?;
    let locale = match input.locale.as_deref() {
        None => None,
        Some(raw) => Some(
            MessageLocale::parse(raw)
                .ok_or_else(|| WebError::BadRequest("invalid locale".into()))?,
        ),
    };
    Ok(CampaignRequest {
        title: input.title,
        body: input.body,
        level: input.level,
        link: input.link,
        category,
        audience: input.audience.into(),
        channels,
        draft_id: input.draft_id,
        locale,
        sms_template_key: input.sms_template_key,
        sms_params: input.sms_params,
    })
}

async fn preview_campaign(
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
async fn require_draft_owner(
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

async fn save_draft(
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

async fn send_campaign(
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

async fn cancel_campaign(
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

async fn list_suppressions(
    user: CurrentUser,
    State(store): State<SharedSuppressions>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.suppression.manage")
        .or_else(|_| require_perm(&user, "messaging.campaign.read"))?;
    let (start, limit) = parse_page(&params)?;
    let (rows, total) = store.list(start, limit).await.map_err(WebError::Internal)?;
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

async fn remove_suppression(
    user: CurrentUser,
    Path(id): Path<String>,
    State(store): State<SharedSuppressions>,
    State(audit): State<SharedAudit>,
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

async fn list_campaigns(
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

async fn get_campaign(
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
        .delivery_stats(Some(&id))
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "data": row,
        "stats": stats,
        "progress": stats.progress_json(),
        "truth": stats.truth(),
    })))
}

fn want_plaintext_pii(user: &CurrentUser, params: &BTreeMap<String, String>) -> bool {
    matches!(
        params.get("include_address").map(String::as_str),
        Some("1" | "true")
    ) && has_perm(user, "messaging.delivery.pii")
}

fn delivery_json(row: &DeliveryRecord, plaintext: bool) -> Value {
    let mut value = serde_json::to_value(row).unwrap_or_else(|_| json!({}));
    if plaintext {
        return value;
    }
    if let Some(object) = value.as_object_mut() {
        if let Some(address) = row.address.as_deref() {
            object.insert("address".into(), json!(mask_delivery_address(address)));
        }
        if let Some(error) = row.error.as_deref() {
            object.insert("error".into(), json!(mask_error(error)));
        }
    }
    value
}

async fn list_deliveries(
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
            .delivery_stats(filter.campaign_id.as_deref())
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

#[derive(Deserialize)]
struct RetryIn {
    ids: Vec<String>,
}

async fn retry_deliveries_route(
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

async fn retry_campaign_failed(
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

fn csv_escape(raw: &str) -> String {
    if raw.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw.to_string()
    }
}

fn deliveries_to_csv(rows: &[DeliveryRecord], plaintext: bool) -> String {
    // When masked, header names themselves list the redacted columns.
    let header = if plaintext {
        "id,campaign_id,user_id,channel,address,status,error,attempts,updated_at_unix\n"
    } else {
        "id,campaign_id,user_id,channel,address_redacted,status,error_redacted,attempts,updated_at_unix\n"
    };
    let mut out = String::from(header);
    for row in rows {
        let address = row.address.as_deref().unwrap_or("");
        let error = row.error.as_deref().unwrap_or("");
        let (address_out, error_out) = if plaintext {
            (address.to_string(), error.to_string())
        } else {
            (
                if address.is_empty() {
                    String::new()
                } else {
                    mask_delivery_address(address)
                },
                if error.is_empty() {
                    String::new()
                } else {
                    mask_error(error)
                },
            )
        };
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{}\n",
            csv_escape(&row.id),
            csv_escape(row.campaign_id.as_deref().unwrap_or("")),
            csv_escape(&row.user_id),
            csv_escape(&row.channel),
            csv_escape(&address_out),
            csv_escape(&row.status),
            csv_escape(&error_out),
            row.attempts,
            row.updated_at_unix,
        ));
    }
    out
}

async fn export_deliveries(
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

/// Test/helper: notify a single user (requires campaign.send for now).
async fn notify_user(
    user: CurrentUser,
    headers: HeaderMap,
    State(MessagingTenantScoped(tenant_scoped)): State<MessagingTenantScoped>,
    State(publisher): State<SharedPublisher>,
    Json(input): Json<NotifyRequest>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.send")?;
    let key = match client_idempotency_key(&headers, None) {
        Ok(k) => k,
        Err(_) => IdempotencyKey::new(format!("notify:{}:{}", input.user_id, Uuid::new_v4()))
            .map_err(|e| WebError::BadRequest(e.to_string()))?,
    };
    let id = publisher
        .notify_user(&user_ctx(&user, tenant_scoped)?, &key, input)
        .await
        .map_err(map_api)?;
    Ok(Json(json!({ "data": { "id": id } })))
}

/// Per-process test-send rate limit (5 / operator / minute).
#[derive(Default)]
pub struct TestSendLimiter {
    hits: Mutex<HashMap<String, Vec<u64>>>,
}

impl TestSendLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn check(&self, operator_id: &str, now: u64) -> Result<(), WebError> {
        let mut guard = self.hits.lock().unwrap_or_else(|e| e.into_inner());
        let window_start = now.saturating_sub(60);
        let entry = guard.entry(operator_id.to_string()).or_default();
        entry.retain(|ts| *ts > window_start);
        if entry.len() >= 5 {
            return Err(WebError::TooManyRequests(
                "test-send limited to 5 per minute".into(),
            ));
        }
        entry.push(now);
        Ok(())
    }
}

#[derive(Clone)]
pub struct MessagingHttpState {
    pub inbox: SharedInbox,
    pub campaigns: SharedCampaigns,
    pub publisher: SharedPublisher,
    pub suppressions: SharedSuppressions,
    pub audit: SharedAudit,
    pub template_store: Arc<dyn TemplateStore>,
    pub email: Arc<dyn EmailTransport>,
    pub optouts: Arc<dyn OptoutStore>,
    pub test_send_limiter: Arc<TestSendLimiter>,
    /// Extra destinations allowed for template test-send
    /// (`FORGE_MESSAGING_TEST_SEND_ALLOW`, comma-separated, already normalized).
    pub test_send_allow: Arc<[String]>,
    pub tenant_scoped: bool,
}

#[derive(Clone, Copy)]
pub struct MessagingTenantScoped(pub bool);

macro_rules! msg_from_ref {
    ($field:ident, $ty:ty) => {
        impl axum::extract::FromRef<MessagingHttpState> for $ty {
            fn from_ref(state: &MessagingHttpState) -> Self {
                state.$field.clone()
            }
        }
    };
}
msg_from_ref!(inbox, SharedInbox);
msg_from_ref!(campaigns, SharedCampaigns);
msg_from_ref!(publisher, SharedPublisher);
msg_from_ref!(suppressions, SharedSuppressions);
msg_from_ref!(audit, SharedAudit);
msg_from_ref!(template_store, Arc<dyn TemplateStore>);
msg_from_ref!(email, Arc<dyn EmailTransport>);
msg_from_ref!(optouts, Arc<dyn OptoutStore>);
msg_from_ref!(test_send_limiter, Arc<TestSendLimiter>);
msg_from_ref!(test_send_allow, Arc<[String]>);
impl axum::extract::FromRef<MessagingHttpState> for MessagingTenantScoped {
    fn from_ref(state: &MessagingHttpState) -> Self {
        Self(state.tenant_scoped)
    }
}

/// Protected messaging routes (state already applied).
pub fn protected_routes(state: MessagingHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/messaging/inbox")
        .route(Method::POST, "/admin/messaging/inbox/read")
        .route(Method::POST, "/admin/messaging/inbox/unread")
        .route(Method::POST, "/admin/messaging/inbox/assign")
        .route(Method::POST, "/admin/messaging/inbox/read-all")
        .route(Method::POST, "/admin/messaging/inbox/delete")
        .route(Method::POST, "/admin/messaging/inbox/clear-read")
        .route(Method::GET, "/admin/messaging/channels")
        .route(Method::GET, "/admin/messaging/suppressions")
        .route(Method::POST, "/admin/messaging/suppressions")
        .route(Method::POST, "/admin/messaging/suppressions/{id}/delete")
        .route(Method::GET, "/admin/messaging/campaigns")
        .route(Method::POST, "/admin/messaging/campaigns")
        .route(Method::GET, "/admin/messaging/campaigns/{id}")
        .route(Method::POST, "/admin/messaging/campaigns/preview")
        .route(Method::POST, "/admin/messaging/campaigns/send")
        .route(Method::POST, "/admin/messaging/campaigns/{id}/cancel")
        .route(Method::POST, "/admin/messaging/campaigns/{id}/retry-failed")
        .route(Method::GET, "/admin/messaging/deliveries")
        .route(Method::GET, "/admin/messaging/deliveries/export")
        .route(Method::POST, "/admin/messaging/deliveries/retry")
        .route(Method::POST, "/admin/messaging/notify")
        .route(Method::POST, "/admin/messaging/templates/{id}/preview")
        .route(Method::POST, "/admin/messaging/templates/{id}/test-send")
        .route(
            Method::POST,
            "/admin/messaging/optouts/{user_id}/{channel}/revoke",
        );
    let router = Router::new()
        .route("/admin/messaging/inbox", get(list_inbox))
        .route("/admin/messaging/inbox/read", post(mark_read))
        .route("/admin/messaging/inbox/unread", post(mark_unread))
        .route("/admin/messaging/inbox/assign", post(assign_inbox))
        .route("/admin/messaging/inbox/read-all", post(read_all))
        .route("/admin/messaging/inbox/delete", post(delete_inbox))
        .route("/admin/messaging/inbox/clear-read", post(clear_read_inbox))
        .route("/admin/messaging/channels", get(channel_capabilities))
        .route(
            "/admin/messaging/suppressions",
            get(list_suppressions).post(add_suppression),
        )
        .route(
            "/admin/messaging/suppressions/{id}/delete",
            post(remove_suppression),
        )
        .route(
            "/admin/messaging/campaigns",
            get(list_campaigns).post(save_draft),
        )
        .route("/admin/messaging/campaigns/{id}", get(get_campaign))
        .route("/admin/messaging/campaigns/preview", post(preview_campaign))
        .route("/admin/messaging/campaigns/send", post(send_campaign))
        .route(
            "/admin/messaging/campaigns/{id}/cancel",
            post(cancel_campaign),
        )
        .route(
            "/admin/messaging/campaigns/{id}/retry-failed",
            post(retry_campaign_failed),
        )
        .route("/admin/messaging/deliveries", get(list_deliveries))
        .route("/admin/messaging/deliveries/export", get(export_deliveries))
        .route(
            "/admin/messaging/deliveries/retry",
            post(retry_deliveries_route),
        )
        .route("/admin/messaging/notify", post(notify_user))
        .route(
            "/admin/messaging/templates/{id}/preview",
            post(preview_template),
        )
        .route(
            "/admin/messaging/templates/{id}/test-send",
            post(test_send_template),
        )
        .route(
            "/admin/messaging/optouts/{user_id}/{channel}/revoke",
            post(revoke_optout),
        )
        .with_state(state);
    RouterContribution::new(router, catalog)
}

#[derive(Debug, Deserialize)]
struct TemplatePreviewIn {
    #[serde(default)]
    variables: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct TemplateTestSendIn {
    destination: String,
    #[serde(default)]
    variables: BTreeMap<String, String>,
}

async fn preview_template(
    user: CurrentUser,
    State(store): State<Arc<dyn TemplateStore>>,
    Path(id): Path<String>,
    Json(body): Json<TemplatePreviewIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.template.read")?;
    let template = store
        .get_by_id(&id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    validate_template(&template).map_err(map_api)?;
    let rendered = render_template(&template, &body.variables).map_err(map_api)?;
    Ok(Json(json!({
        "subject": rendered.subject,
        "text": rendered.text,
        "html": rendered.html,
        "sms_mapping": rendered.sms_mapping,
    })))
}

fn operator_self_emails(user: &CurrentUser) -> Vec<String> {
    let mut out = Vec::new();
    for raw in [
        user.user.attrs.get("email"),
        user.identity.attrs.get("email"),
        Some(user.user.username.as_str()),
    ]
    .into_iter()
    .flatten()
    {
        if let Ok(normalized) = forge_module_messaging_api::normalize_address(Channel::Email, raw) {
            if !out.iter().any(|e| e == &normalized) {
                out.push(normalized);
            }
        }
    }
    out
}

fn destination_allowed_for_test_send(
    user: &CurrentUser,
    destination: &str,
    allowlist: &[String],
) -> Result<String, WebError> {
    let normalized = forge_module_messaging_api::normalize_address(Channel::Email, destination)
        .map_err(|_| WebError::BadRequest("invalid test-send destination".into()))?;
    let self_ok = operator_self_emails(user)
        .iter()
        .any(|email| email == &normalized);
    let allow_ok = allowlist.iter().any(|email| email == &normalized);
    if self_ok || allow_ok {
        Ok(normalized)
    } else {
        Err(WebError::BadRequest(
            "test-send destination must be the operator email or an allowlisted address".into(),
        ))
    }
}

async fn test_send_template(
    user: CurrentUser,
    State(store): State<Arc<dyn TemplateStore>>,
    State(email): State<Arc<dyn EmailTransport>>,
    State(limiter): State<Arc<TestSendLimiter>>,
    State(allowlist): State<Arc<[String]>>,
    State(audit): State<SharedAudit>,
    Path(id): Path<String>,
    Json(body): Json<TemplateTestSendIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.template.test_send")?;
    let destination = destination_allowed_for_test_send(&user, &body.destination, &allowlist)?;
    let template = store
        .get_by_id(&id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    validate_template(&template).map_err(map_api)?;
    if template.channel != Channel::Email {
        return Err(WebError::BadRequest(
            "test-send currently supports email templates only".into(),
        ));
    }
    limiter.check(&user.user.id, unix_now())?;
    let rendered = render_template(&template, &body.variables).map_err(map_api)?;
    let subject = format!(
        "[TEST] {}",
        rendered
            .subject
            .unwrap_or_else(|| template.template_key.clone())
    );
    email
        .send(&EmailMessage {
            to: destination,
            subject,
            text: rendered.text,
            html: rendered.html,
            reply_to: None,
            list_unsubscribe: None,
            auto_submitted: true,
            message_id: None,
        })
        .await
        .map_err(|e| WebError::BadGateway(e.to_string()))?;
    audit
        .append(AuditEntry::new(
            Some(user.user.id.clone()),
            "messaging.templates",
            Some(id.clone()),
            "test_send",
            None,
            Some(json!({ "destination_masked": true })),
        ))
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true })))
}

async fn revoke_optout(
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
        .revoke(RecipientKind::Operator, &user_id, channel)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true, "removed": removed })))
}

/// Public unsubscribe endpoints (no auth). GET never writes; POST records opt-out.
#[derive(Clone)]
pub struct MessagingPublicState {
    pub signer: Option<Arc<UnsubscribeSigner>>,
    pub optouts: Arc<dyn OptoutStore>,
}

impl axum::extract::FromRef<MessagingPublicState> for Option<Arc<UnsubscribeSigner>> {
    fn from_ref(state: &MessagingPublicState) -> Self {
        state.signer.clone()
    }
}

impl axum::extract::FromRef<MessagingPublicState> for Arc<dyn OptoutStore> {
    fn from_ref(state: &MessagingPublicState) -> Self {
        state.optouts.clone()
    }
}

#[derive(Debug, Deserialize)]
struct UnsubscribeQuery {
    token: Option<String>,
}

fn html_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn unsubscribe_confirm_page(token: &str, channel: &str) -> String {
    let token = html_escape(token);
    let channel = html_escape(channel);
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width, initial-scale=1"/>
<title>Unsubscribe</title>
<style>
body{{font-family:system-ui,sans-serif;margin:0;background:#f6f7f9;color:#1a1a1a}}
main{{max-width:28rem;margin:4rem auto;padding:1.5rem;background:#fff;border:1px solid #e5e7eb}}
h1{{font-size:1.25rem;margin:0 0 .75rem}}
p{{margin:0 0 1rem;line-height:1.5}}
button{{appearance:none;border:0;background:#111;color:#fff;padding:.65rem 1rem;cursor:pointer}}
</style>
</head>
<body>
<main>
<h1>Unsubscribe</h1>
<p>Stop marketing messages on channel <strong>{channel}</strong>.</p>
<form method="post" action="/messaging/unsubscribe?token={token}">
<button type="submit">Confirm unsubscribe</button>
</form>
</main>
</body>
</html>"#
    )
}

async fn unsubscribe_get(
    State(state): State<MessagingPublicState>,
    Query(query): Query<UnsubscribeQuery>,
) -> Result<Response, WebError> {
    let Some(signer) = state.signer.as_ref() else {
        return Err(WebError::Unavailable(
            "unsubscribe is not configured".into(),
        ));
    };
    let token = query
        .token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| WebError::BadRequest("token required".into()))?;
    let claims = signer.verify(token).map_err(WebError::BadRequest)?;
    Ok(Html(unsubscribe_confirm_page(token, claims.channel.as_str())).into_response())
}

async fn unsubscribe_post(
    State(state): State<MessagingPublicState>,
    Query(query): Query<UnsubscribeQuery>,
) -> Result<Response, WebError> {
    let Some(signer) = state.signer.as_ref() else {
        return Err(WebError::Unavailable(
            "unsubscribe is not configured".into(),
        ));
    };
    let token = query
        .token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| WebError::BadRequest("token required".into()))?;
    let claims = signer.verify(token).map_err(WebError::BadRequest)?;
    let now = unix_now();
    state
        .optouts
        .put(
            RecipientKind::Operator,
            &claims.user_id,
            claims.channel,
            "unsubscribe",
            now,
        )
        .await
        .map_err(WebError::Internal)?;
    tracing::info!(
        user_id = %claims.user_id,
        channel = %claims.channel.as_str(),
        source = "unsubscribe",
        "messaging opt-out recorded"
    );
    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        "ok",
    )
        .into_response())
}

pub fn public_route_catalog() -> RouteCatalog {
    RouteCatalog::new()
        .route(Method::GET, "/messaging/unsubscribe")
        .route(Method::POST, "/messaging/unsubscribe")
}

pub fn public_routes(state: MessagingPublicState) -> PublicRouterContribution {
    let catalog = public_route_catalog();
    let router = Router::new()
        .route(
            "/messaging/unsubscribe",
            get(unsubscribe_get).post(unsubscribe_post),
        )
        .with_state(state);
    PublicRouterContribution::new(router, catalog)
}
