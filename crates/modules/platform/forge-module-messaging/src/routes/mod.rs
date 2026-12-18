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

mod inbox;
mod campaigns;
mod deliveries;
mod suppressions;
mod templates;
mod unsubscribe;

use inbox::*;
use campaigns::*;
use deliveries::*;
use suppressions::*;
use templates::*;
use unsubscribe::*;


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
    let tenant = match actor_tenant(user) {
        Some(value) => Some(
            forge_kernel::core::TenantId::new(value)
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
    if let Some(tenant) = raw
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
    {
        return Some(tenant);
    }
    // Session TenantBinding is authoritative when attrs were not stamped
    // (e.g. test AuthSession injection without middleware).
    user.tenant.as_tenant_id().map(str::to_string)
}

/// Effective tenant for tenant-owned rows (templates / campaigns / suppressions).
/// Fails closed for a `Global` (platform) session that selected no tenant
/// context (ADR-031 §4).
fn recipient_tenant(user: &CurrentUser) -> Result<String, WebError> {
    if let Some(tenant) = actor_tenant(user) {
        return Ok(tenant);
    }
    match &user.tenant {
        forge_auth::TenantBinding::Tenant { tenant_id } => Ok(tenant_id.clone()),
        forge_auth::TenantBinding::Global => Err(WebError::Forbidden("tenant_required".into())),
    }
}

/// Dual-shell inbox identity: Global → deployment domain; Tenant binding →
/// that tenant. Control never reads tenant inbox rows.
fn operator_recipient(user: &CurrentUser) -> Result<Recipient, WebError> {
    match &user.tenant {
        forge_auth::TenantBinding::Global => Ok(Recipient::operator_deployment(&user.user.id)),
        forge_auth::TenantBinding::Tenant { .. } => Ok(Recipient::operator_in(
            recipient_tenant(user)?,
            &user.user.id,
        )),
    }
}

fn campaign_visible(campaign: &CampaignRecord, user: &CurrentUser) -> bool {
    // Audience JSON no longer carries `_tenant` — the row's tenant_id is the
    // sole ownership stamp (ADR-031 §1).
    actor_tenant(user).is_none_or(|tenant| campaign.tenant_id == tenant)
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




#[derive(Deserialize)]
struct ReadIn {
    ids: Vec<String>,
}



#[derive(Deserialize)]
struct AssignIn {
    ids: Vec<String>,
    user_id: String,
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







#[derive(Deserialize)]
struct SuppressIn {
    channel: String,
    address: String,
    reason: Option<String>,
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


#[derive(Deserialize)]
struct RetryIn {
    ids: Vec<String>,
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
