//! Public + member-authenticated `/member/auth/*` routes (C-end).

use crate::store::{
    oauth_dry_run, resolve_member_tenant, Member, MemberTenantGate, MemberTenantPolicy,
    SharedMembers, SharedWeChatLogin,
};
use crate::verification_service::{VerificationServiceError, VerificationServiceSlot};
use axum::extract::{ConnectInfo, FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_admin_runtime::SharedAudit;
use forge_auth::{bearer_token_from_headers, AuthError, MemberPrincipal, MemberSessionResolver};
use forge_module_messaging_api::VerificationChannel;
use forge_web_axum::{
    MemberRouterContribution, PublicRouterContribution, RouteCatalog, RouterContribution, WebError,
};
use http::{HeaderMap, Method};
use serde::Deserialize;
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;
use std::{net::SocketAddr, sync::Arc};
use uuid::Uuid;

const SESSION_TTL: Duration = Duration::from_secs(30 * 24 * 3600);

fn social_member_for_tenant(member: Member, tenant: &str) -> Result<Member, WebError> {
    if member.tenant_id == tenant {
        Ok(member)
    } else {
        Err(WebError::Forbidden(
            "social identity belongs to another tenant".into(),
        ))
    }
}

fn member_json(m: &Member) -> Value {
    json!({
        "id": m.id,
        "tenant_id": m.tenant_id,
        "email": m.email,
        "mobile": m.mobile,
        "nickname": m.nickname,
        "avatar": m.avatar,
        "status": m.status,
        "last_login_at": m.last_login_at,
        "test_only": m.test_only,
    })
}

/// Admin list/detail filter: `None` when tenant mode is off; actor tenant when required.
fn admin_tenant_filter(
    user: &forge_auth::CurrentUser,
    tenant_scoped: bool,
) -> Result<Option<String>, WebError> {
    if !tenant_scoped {
        return Ok(None);
    }
    if forge_auth::has_permission(user, "*") {
        return Ok(forge_kernel::core::attrs_tenant_context(&user.user.attrs).map(str::to_string));
    }
    let Some(tenant) = forge_kernel::core::attrs_tenant(&user.user.attrs) else {
        return Err(WebError::Forbidden("tenant_required".into()));
    };
    forge_kernel::core::validate_tenant_id(tenant)
        .map(Some)
        .map_err(|_| WebError::Forbidden("tenant_invalid".into()))
}

fn member_visible_to_admin(member: &Member, tenant_filter: Option<&str>) -> bool {
    match tenant_filter {
        Some(tenant) => member.tenant_id == tenant,
        None => true,
    }
}

fn request_member_tenant(
    policy: &MemberTenantPolicy,
    headers: &HeaderMap,
) -> Result<String, WebError> {
    resolve_member_tenant(policy, headers).map_err(|code| match code.as_str() {
        "tenant_required" => WebError::BadRequest("tenant_required".into()),
        "tenant_not_allowed" => WebError::Forbidden("tenant_not_allowed".into()),
        other => WebError::BadRequest(other.into()),
    })
}

async fn resolve_request_tenant(
    state: &MemberPublicState,
    headers: &HeaderMap,
) -> Result<String, WebError> {
    let tenant = request_member_tenant(&state.tenant_policy, headers)?;
    if let Some(gate) = state.tenant_gate.as_ref() {
        if !gate
            .tenant_enabled(&tenant)
            .await
            .map_err(WebError::Internal)?
        {
            return Err(WebError::Forbidden("tenant_disabled".into()));
        }
    }
    Ok(tenant)
}

/// Shared gate for C-end login / session use.
pub fn assert_member_active(m: &Member) -> Result<(), WebError> {
    if m.status != "active" {
        Err(WebError::Forbidden("member disabled".into()))
    } else {
        Ok(())
    }
}

async fn finish_login(
    store: &SharedMembers,
    member: &Member,
) -> Result<(String, Member), WebError> {
    assert_member_active(member)?;
    store
        .touch_last_login(&member.id)
        .await
        .map_err(WebError::Internal)?;
    let token = store
        .issue_session(&member.id, SESSION_TTL)
        .await
        .map_err(|e| {
            if e.contains("disabled") {
                WebError::Forbidden(e)
            } else {
                WebError::Internal(e)
            }
        })?;
    let refreshed = store
        .get(&member.id)
        .await
        .map_err(WebError::Internal)?
        .unwrap_or_else(|| member.clone());
    Ok((token, refreshed))
}

/// `MemberSessionResolver` backed by [`SharedMembers`].
pub struct MembersSessionResolver {
    members: SharedMembers,
}

impl MembersSessionResolver {
    pub fn new(members: SharedMembers) -> Self {
        Self { members }
    }
}

impl MemberSessionResolver for MembersSessionResolver {
    fn resolve<'a>(
        &'a self,
        token: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<MemberPrincipal>, AuthError>> + Send + 'a>> {
        Box::pin(async move {
            let member = self
                .members
                .resolve_session(token)
                .await
                .map_err(AuthError::Message)?;
            let Some(member) = member else {
                return Ok(None);
            };
            if member.status != "active" {
                return Ok(None);
            }
            Ok(Some(MemberPrincipal {
                member_id: member.id,
                tenant_id: member.tenant_id,
                test_only: member.test_only,
            }))
        })
    }
}

pub trait ClientAddressResolver: Send + Sync {
    fn resolve(&self, headers: &http::HeaderMap, peer: Option<SocketAddr>) -> String;
}

#[derive(Clone, Copy)]
struct PeerAddress(Option<SocketAddr>);

impl<S> FromRequestParts<S> for PeerAddress
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> impl std::future::Future<Output = Result<Self, Self::Rejection>> + Send {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(peer)| *peer);
        async move { Ok(Self(peer)) }
    }
}

pub struct DefaultClientAddressResolver {
    trust_forwarded: bool,
}

impl DefaultClientAddressResolver {
    pub fn new(trust_forwarded: bool) -> Self {
        Self { trust_forwarded }
    }
}

impl ClientAddressResolver for DefaultClientAddressResolver {
    fn resolve(&self, headers: &http::HeaderMap, peer: Option<SocketAddr>) -> String {
        if self.trust_forwarded {
            if let Some(value) = headers
                .get("x-forwarded-for")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.split(',').next())
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                return value.to_string();
            }
            if let Some(value) = headers
                .get("x-real-ip")
                .and_then(|value| value.to_str().ok())
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                return value.to_string();
            }
        }
        peer.map(|peer| peer.ip().to_string())
            .unwrap_or_else(|| "unknown".into())
    }
}

async fn me(
    principal: MemberPrincipal,
    State(store): State<SharedMembers>,
) -> Result<Json<Value>, WebError> {
    let member = store
        .get(&principal.member_id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    assert_member_active(&member)?;
    Ok(Json(json!({ "member": member_json(&member) })))
}

#[derive(Deserialize)]
struct VerificationSendIn {
    channel: VerificationChannel,
    destination: String,
    #[serde(default)]
    locale: Option<String>,
}

async fn verification_send(
    headers: HeaderMap,
    PeerAddress(peer): PeerAddress,
    State(state): State<MemberPublicState>,
    Json(body): Json<VerificationSendIn>,
) -> Result<Json<Value>, WebError> {
    let tenant = resolve_request_tenant(&state, &headers).await?;
    let ip = state.client_address.resolve(&headers, peer);
    let locale = match body.locale.as_deref() {
        None | Some("") => forge_module_messaging_api::MessageLocale::default(),
        Some(raw) => forge_module_messaging_api::MessageLocale::parse(raw).ok_or_else(|| {
            WebError::BadRequest(format!("unknown locale '{raw}' (expected zh|en)"))
        })?,
    };
    let result = state
        .verification
        .0
        .send(body.channel, &body.destination, &ip, locale, &tenant)
        .await
        .map_err(verification_web_error)?;
    Ok(Json(json!({
        "ok": true,
        "delivery": match result.delivery_mode {
            forge_module_messaging_api::VerificationDeliveryMode::Live => "live",
            forge_module_messaging_api::VerificationDeliveryMode::Test => "test",
        },
        "expires_at": result.expires_at,
    })))
}

#[derive(Deserialize)]
struct VerificationLoginIn {
    channel: VerificationChannel,
    destination: String,
    code: String,
}

async fn verification_login(
    headers: HeaderMap,
    PeerAddress(peer): PeerAddress,
    State(state): State<MemberPublicState>,
    Json(body): Json<VerificationLoginIn>,
) -> Result<Json<Value>, WebError> {
    let tenant = resolve_request_tenant(&state, &headers).await?;
    let ip = state.client_address.resolve(&headers, peer);
    let member = state
        .verification
        .0
        .verify_for_login(body.channel, &body.destination, &body.code, &ip, &tenant)
        .await
        .map_err(verification_web_error)?;
    let (token, member) = finish_login(&state.members, &member).await?;
    Ok(Json(json!({
        "token": token,
        "token_type": "Bearer",
        "member": member_json(&member),
    })))
}

#[derive(Deserialize)]
struct VerificationBindIn {
    channel: VerificationChannel,
    destination: String,
    code: String,
}

async fn verification_bind(
    principal: MemberPrincipal,
    headers: HeaderMap,
    PeerAddress(peer): PeerAddress,
    State(verification): State<VerificationServiceSlot>,
    State(client_address): State<Arc<dyn ClientAddressResolver>>,
    Json(body): Json<VerificationBindIn>,
) -> Result<Json<Value>, WebError> {
    let ip = client_address.resolve(&headers, peer);
    let updated = verification
        .0
        .verify_for_bind(
            &principal.member_id,
            body.channel,
            &body.destination,
            &body.code,
            &ip,
        )
        .await
        .map_err(verification_web_error)?;
    Ok(Json(json!({ "member": member_json(&updated) })))
}

fn verification_web_error(error: VerificationServiceError) -> WebError {
    match error {
        VerificationServiceError::Invalid(message) => WebError::BadRequest(message),
        VerificationServiceError::Forbidden(message) if message.contains("verification code") => {
            WebError::Unauthorized(message)
        }
        VerificationServiceError::Forbidden(message) => WebError::Forbidden(message),
        VerificationServiceError::RateLimited(message) => WebError::TooManyRequests(message),
        VerificationServiceError::DeliveryRejected(message) => WebError::BadGateway(message),
        VerificationServiceError::DeliveryUnavailable(message) => WebError::Unavailable(message),
        VerificationServiceError::Internal(message) => WebError::Internal(message),
    }
}

#[cfg(test)]
mod verification_error_tests {
    use super::*;

    #[test]
    fn provider_rejection_maps_to_bad_gateway() {
        let error = verification_web_error(VerificationServiceError::DeliveryRejected(
            "provider template rejected".into(),
        ));
        assert_eq!(error.status(), http::StatusCode::BAD_GATEWAY);
    }
}

#[derive(Deserialize)]
struct MnpLoginIn {
    application_id: String,
    code: String,
}

async fn wechat_mnp_login(
    headers: HeaderMap,
    State(state): State<MemberPublicState>,
    Json(body): Json<MnpLoginIn>,
) -> Result<Json<Value>, WebError> {
    if body.code.trim().is_empty() {
        return Err(WebError::BadRequest("code required".into()));
    }
    if body.application_id.trim().is_empty() {
        return Err(WebError::BadRequest("application_id required".into()));
    }
    let tenant = resolve_request_tenant(&state, &headers).await?;
    let store = &state.members;
    let (openid, unionid) = state
        .wechat
        .mnp_login(body.application_id.trim(), body.code.trim())
        .await
        .map_err(WebError::Internal)?;
    let member = if let Some(u) = unionid.as_deref() {
        if let Some(m) = store.find_by_unionid(u).await.map_err(WebError::Internal)? {
            let m = social_member_for_tenant(m, &tenant)?;
            store
                .bind_social(&m.id, "wechat_mnp", &openid, unionid.as_deref())
                .await
                .map_err(WebError::Internal)?;
            m
        } else {
            match store
                .find_by_social("wechat_mnp", &openid)
                .await
                .map_err(WebError::Internal)?
            {
                Some(m) => social_member_for_tenant(m, &tenant)?,
                None => {
                    let m = store
                        .create_with_identity(None, "微信用户", &tenant)
                        .await
                        .map_err(WebError::Internal)?;
                    store
                        .bind_social(&m.id, "wechat_mnp", &openid, unionid.as_deref())
                        .await
                        .map_err(WebError::Internal)?;
                    m
                }
            }
        }
    } else {
        match store
            .find_by_social("wechat_mnp", &openid)
            .await
            .map_err(WebError::Internal)?
        {
            Some(m) => social_member_for_tenant(m, &tenant)?,
            None => {
                let m = store
                    .create_with_identity(None, "微信用户", &tenant)
                    .await
                    .map_err(WebError::Internal)?;
                store
                    .bind_social(&m.id, "wechat_mnp", &openid, None)
                    .await
                    .map_err(WebError::Internal)?;
                m
            }
        }
    };
    let (token, member) = finish_login(store, &member).await?;
    Ok(Json(json!({
        "token": token,
        "token_type": "Bearer",
        "member": member_json(&member),
    })))
}

#[derive(Deserialize)]
struct OaLoginIn {
    application_id: String,
    code: String,
}

async fn wechat_oa_login(
    headers: HeaderMap,
    State(state): State<MemberPublicState>,
    Json(body): Json<OaLoginIn>,
) -> Result<Json<Value>, WebError> {
    if body.code.trim().is_empty() {
        return Err(WebError::BadRequest("code required".into()));
    }
    if body.application_id.trim().is_empty() {
        return Err(WebError::BadRequest("application_id required".into()));
    }
    let tenant = resolve_request_tenant(&state, &headers).await?;
    let store = &state.members;
    let (openid, unionid) = state
        .wechat
        .oa_login(body.application_id.trim(), body.code.trim())
        .await
        .map_err(WebError::Internal)?;
    let member = match store
        .find_by_social("wechat_oa", &openid)
        .await
        .map_err(WebError::Internal)?
    {
        Some(m) => social_member_for_tenant(m, &tenant)?,
        None => {
            if let Some(u) = unionid.as_deref() {
                if let Some(m) = store.find_by_unionid(u).await.map_err(WebError::Internal)? {
                    let m = social_member_for_tenant(m, &tenant)?;
                    store
                        .bind_social(&m.id, "wechat_oa", &openid, Some(u))
                        .await
                        .map_err(WebError::Internal)?;
                    m
                } else {
                    let m = store
                        .create_with_identity(None, "公众号用户", &tenant)
                        .await
                        .map_err(WebError::Internal)?;
                    store
                        .bind_social(&m.id, "wechat_oa", &openid, Some(u))
                        .await
                        .map_err(WebError::Internal)?;
                    m
                }
            } else {
                let m = store
                    .create_with_identity(None, "公众号用户", &tenant)
                    .await
                    .map_err(WebError::Internal)?;
                store
                    .bind_social(&m.id, "wechat_oa", &openid, None)
                    .await
                    .map_err(WebError::Internal)?;
                m
            }
        }
    };
    let (token, member) = finish_login(store, &member).await?;
    Ok(Json(json!({
        "token": token,
        "token_type": "Bearer",
        "member": member_json(&member),
    })))
}

#[derive(Deserialize)]
struct OAuthStartQuery {
    redirect_uri: Option<String>,
}

async fn oauth_start(
    Path(provider): Path<String>,
    Query(q): Query<OAuthStartQuery>,
) -> Result<Json<Value>, WebError> {
    let provider = provider.trim().to_lowercase();
    if provider.is_empty() {
        return Err(WebError::BadRequest("provider required".into()));
    }
    if !oauth_dry_run() {
        return Err(WebError::Unavailable(
            "live OAuth/OIDC token exchange is not bound; set FORGE_OAUTH_DRY_RUN=1 for synthetic login or wire an IdP adapter".into(),
        ));
    }
    let state = Uuid::new_v4().to_string();
    let redirect = q
        .redirect_uri
        .unwrap_or_else(|| format!("/member/auth/oauth/{provider}/callback"));
    Ok(Json(json!({
        "provider": provider,
        "state": state,
        "redirect_uri": redirect,
        "dry_run": true,
        "authorize_hint":
            "Dry-run only: POST callback with any code. Live mode requires IdP adapter (FORGE_OAUTH_DRY_RUN=0).",
        "callback": format!("/member/auth/oauth/{provider}/callback"),
    })))
}

#[derive(Deserialize)]
struct OAuthCallbackIn {
    code: String,
    state: Option<String>,
}

async fn oauth_callback(
    headers: HeaderMap,
    Path(provider): Path<String>,
    State(state): State<MemberPublicState>,
    Json(body): Json<OAuthCallbackIn>,
) -> Result<Json<Value>, WebError> {
    let provider = provider.trim().to_lowercase();
    if body.code.trim().is_empty() {
        return Err(WebError::BadRequest("code required".into()));
    }
    if !oauth_dry_run() {
        return Err(WebError::Unavailable(
            "live OAuth/OIDC token exchange is not bound; set FORGE_OAUTH_DRY_RUN=1 for synthetic login or wire an IdP adapter".into(),
        ));
    }
    let tenant = resolve_request_tenant(&state, &headers).await?;
    // Dry-run only: treat code as stable openid. Never available when dry-run is off.
    let openid = format!("oauth_{provider}_{}", body.code.trim());
    let store = &state.members;
    let member = match store
        .find_by_social(&provider, &openid)
        .await
        .map_err(WebError::Internal)?
    {
        Some(m) => social_member_for_tenant(m, &tenant)?,
        None => {
            let m = store
                .create_with_identity(None, &format!("{provider}用户"), &tenant)
                .await
                .map_err(WebError::Internal)?;
            store
                .bind_social(&m.id, &provider, &openid, None)
                .await
                .map_err(WebError::Internal)?;
            m
        }
    };
    let (token, member) = finish_login(store, &member).await?;
    Ok(Json(json!({
        "token": token,
        "token_type": "Bearer",
        "member": member_json(&member),
        "state": body.state,
        "dry_run": true,
    })))
}

async fn logout(
    _principal: MemberPrincipal,
    headers: HeaderMap,
    State(store): State<SharedMembers>,
) -> Result<Json<Value>, WebError> {
    let token = bearer_token_from_headers(&headers)
        .ok_or_else(|| WebError::Unauthorized("missing bearer".into()))?;
    let revoked = store
        .revoke_session_token(&token)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true, "revoked": revoked })))
}

#[derive(Deserialize)]
struct ProfileIn {
    nickname: Option<String>,
    avatar: Option<String>,
}

async fn update_profile(
    principal: MemberPrincipal,
    State(store): State<SharedMembers>,
    Json(body): Json<ProfileIn>,
) -> Result<Json<Value>, WebError> {
    if body.nickname.is_none() && body.avatar.is_none() {
        return Err(WebError::BadRequest("nickname or avatar required".into()));
    }
    let updated = store
        .update_profile(&principal.member_id, body.nickname, body.avatar)
        .await
        .map_err(|e| {
            if e.contains("invalid") {
                WebError::BadRequest(e)
            } else {
                WebError::Internal(e)
            }
        })?;
    Ok(Json(json!({ "member": member_json(&updated) })))
}

#[derive(Clone)]
pub struct MemberPublicState {
    pub members: SharedMembers,
    pub wechat: SharedWeChatLogin,
    pub verification: VerificationServiceSlot,
    pub client_address: Arc<dyn ClientAddressResolver>,
    /// Host policy: default tenant + optional `X-Forge-Tenant` header resolution.
    pub tenant_policy: MemberTenantPolicy,
    /// Optional real-time registry gate (disabled/unknown tenants fail closed).
    pub tenant_gate: Option<Arc<dyn MemberTenantGate>>,
}

macro_rules! member_pub_from_ref {
    ($field:ident, $ty:ty) => {
        impl axum::extract::FromRef<MemberPublicState> for $ty {
            fn from_ref(state: &MemberPublicState) -> Self {
                state.$field.clone()
            }
        }
    };
}
member_pub_from_ref!(members, SharedMembers);
member_pub_from_ref!(wechat, SharedWeChatLogin);
member_pub_from_ref!(verification, VerificationServiceSlot);

impl axum::extract::FromRef<MemberPublicState> for Arc<dyn ClientAddressResolver> {
    fn from_ref(state: &MemberPublicState) -> Self {
        state.client_address.clone()
    }
}

/// Public `/member/auth/*` routes (login / OAuth; no session required).
pub fn public_routes(state: MemberPublicState) -> PublicRouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::POST, "/member/auth/verification/send")
        .route(Method::POST, "/member/auth/verification/login")
        .route(Method::POST, "/member/auth/wechat/mnp/login")
        .route(Method::POST, "/member/auth/wechat/oa/login")
        .route(Method::GET, "/member/auth/oauth/{provider}/start")
        .route(Method::POST, "/member/auth/oauth/{provider}/callback");
    let router = Router::new()
        .route("/member/auth/verification/send", post(verification_send))
        .route("/member/auth/verification/login", post(verification_login))
        .route("/member/auth/wechat/mnp/login", post(wechat_mnp_login))
        .route("/member/auth/wechat/oa/login", post(wechat_oa_login))
        .route("/member/auth/oauth/{provider}/start", get(oauth_start))
        .route(
            "/member/auth/oauth/{provider}/callback",
            post(oauth_callback),
        )
        .with_state(state);
    PublicRouterContribution::new(router, catalog)
}

/// State for Bearer-authenticated member self-service routes (ADR-029).
#[derive(Clone)]
pub struct MemberAuthHttpState {
    pub members: SharedMembers,
    pub verification: VerificationServiceSlot,
    pub client_address: Arc<dyn ClientAddressResolver>,
}

macro_rules! member_auth_from_ref {
    ($field:ident, $ty:ty) => {
        impl axum::extract::FromRef<MemberAuthHttpState> for $ty {
            fn from_ref(state: &MemberAuthHttpState) -> Self {
                state.$field.clone()
            }
        }
    };
}
member_auth_from_ref!(members, SharedMembers);
member_auth_from_ref!(verification, VerificationServiceSlot);

impl axum::extract::FromRef<MemberAuthHttpState> for Arc<dyn ClientAddressResolver> {
    fn from_ref(state: &MemberAuthHttpState) -> Self {
        state.client_address.clone()
    }
}

/// Authenticated `/member/auth/{me,profile,verification/bind,logout}` (host mounts behind
/// `member_session_required`).
pub fn authenticated_routes(state: MemberAuthHttpState) -> MemberRouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/member/auth/me")
        .route(Method::POST, "/member/auth/logout")
        .route(Method::POST, "/member/auth/profile")
        .route(Method::POST, "/member/auth/verification/bind");
    let router = Router::new()
        .route("/member/auth/me", get(me))
        .route("/member/auth/logout", post(logout))
        .route("/member/auth/profile", post(update_profile))
        .route("/member/auth/verification/bind", post(verification_bind))
        .with_state(state);
    MemberRouterContribution::new(router, catalog)
}

#[derive(Clone)]
pub struct MemberProtectedState {
    pub members: SharedMembers,
    pub audit: SharedAudit,
    /// When true (`FORGE_TENANT_MODE=required`), Admin APIs isolate by actor `tenant` attr.
    pub tenant_scoped: bool,
}

impl axum::extract::FromRef<MemberProtectedState> for SharedMembers {
    fn from_ref(state: &MemberProtectedState) -> Self {
        state.members.clone()
    }
}

impl axum::extract::FromRef<MemberProtectedState> for SharedAudit {
    fn from_ref(state: &MemberProtectedState) -> Self {
        state.audit.clone()
    }
}

async fn load_admin_member(
    store: &SharedMembers,
    id: &str,
    tenant_filter: Option<&str>,
) -> Result<Member, WebError> {
    let member = store
        .get(id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if !member_visible_to_admin(&member, tenant_filter) {
        return Err(WebError::NotFound);
    }
    Ok(member)
}

/// Admin member list / detail / enable / disable / revoke (state already applied).
pub fn protected_routes(state: MemberProtectedState) -> RouterContribution {
    use axum::extract::{Path, Query};
    use forge_admin_runtime::append_audit;
    use forge_auth::{require_permission as require_perm, CurrentUser};
    use std::collections::BTreeMap;

    async fn list_members(
        user: CurrentUser,
        State(state): State<MemberProtectedState>,
        Query(params): Query<BTreeMap<String, String>>,
    ) -> Result<Json<Value>, WebError> {
        require_perm(&user, "member.read")?;
        let tenant = admin_tenant_filter(&user, state.tenant_scoped)?;
        let page = forge_admin_runtime::parse_page_request(&params, 20, 100)
            .map_err(|error| WebError::BadRequest(error.to_string()))?;
        if let Some(raw_ids) = params.get("ids") {
            let mut ids: Vec<String> = raw_ids
                .split(',')
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .collect();
            ids.truncate(200);
            let rows = state
                .members
                .list_by_ids(&ids, tenant.as_deref())
                .await
                .map_err(WebError::Internal)?;
            let data: Vec<_> = rows.iter().map(member_json).collect();
            let total = data.len();
            return Ok(Json(json!({ "data": data, "total": total })));
        }
        let q = params
            .get("q")
            .map(|s| s.as_str())
            .filter(|s| !s.trim().is_empty());
        let status = params
            .get("status")
            .map(|s| s.as_str())
            .filter(|s| !s.trim().is_empty());
        let (rows, total) = state
            .members
            .list_page(page.offset(), page.page_size, q, status, tenant.as_deref())
            .await
            .map_err(WebError::Internal)?;
        let data: Vec<_> = rows.iter().map(member_json).collect();
        Ok(Json(json!({ "data": data, "total": total })))
    }

    async fn get_member(
        user: CurrentUser,
        Path(id): Path<String>,
        State(state): State<MemberProtectedState>,
    ) -> Result<Json<Value>, WebError> {
        require_perm(&user, "member.read")?;
        let tenant = admin_tenant_filter(&user, state.tenant_scoped)?;
        let member = load_admin_member(&state.members, &id, tenant.as_deref()).await?;
        Ok(Json(json!({ "data": member_json(&member) })))
    }

    async fn disable_member(
        user: CurrentUser,
        Path(id): Path<String>,
        State(state): State<MemberProtectedState>,
    ) -> Result<Json<Value>, WebError> {
        require_perm(&user, "member.update")?;
        let tenant = admin_tenant_filter(&user, state.tenant_scoped)?;
        let before = load_admin_member(&state.members, &id, tenant.as_deref()).await?;
        let member = state
            .members
            .set_status(&id, "disabled")
            .await
            .map_err(WebError::Internal)?;
        let revoked = state
            .members
            .revoke_sessions(&id)
            .await
            .map_err(WebError::Internal)?;
        append_audit(
            &*state.audit,
            Some(&user.user.id),
            "member",
            Some(&id),
            "disable",
            Some(member_json(&before)),
            Some(json!({ "status": "disabled", "sessions_revoked": revoked })),
        )
        .await?;
        Ok(Json(json!({
            "data": member_json(&member),
            "sessions_revoked": revoked,
        })))
    }

    async fn enable_member(
        user: CurrentUser,
        Path(id): Path<String>,
        State(state): State<MemberProtectedState>,
    ) -> Result<Json<Value>, WebError> {
        require_perm(&user, "member.update")?;
        let tenant = admin_tenant_filter(&user, state.tenant_scoped)?;
        let before = load_admin_member(&state.members, &id, tenant.as_deref()).await?;
        let member = state
            .members
            .set_status(&id, "active")
            .await
            .map_err(WebError::Internal)?;
        append_audit(
            &*state.audit,
            Some(&user.user.id),
            "member",
            Some(&id),
            "enable",
            Some(member_json(&before)),
            Some(json!({ "status": "active" })),
        )
        .await?;
        Ok(Json(json!({ "data": member_json(&member) })))
    }

    async fn revoke_member_sessions(
        user: CurrentUser,
        Path(id): Path<String>,
        State(state): State<MemberProtectedState>,
    ) -> Result<Json<Value>, WebError> {
        require_perm(&user, "member.update")?;
        let tenant = admin_tenant_filter(&user, state.tenant_scoped)?;
        let before = load_admin_member(&state.members, &id, tenant.as_deref()).await?;
        let revoked = state
            .members
            .revoke_sessions(&id)
            .await
            .map_err(WebError::Internal)?;
        append_audit(
            &*state.audit,
            Some(&user.user.id),
            "member",
            Some(&id),
            "revoke_sessions",
            Some(member_json(&before)),
            Some(json!({ "sessions_revoked": revoked })),
        )
        .await?;
        Ok(Json(json!({ "ok": true, "sessions_revoked": revoked })))
    }

    #[derive(Deserialize)]
    struct SetTestOnlyIn {
        test_only: bool,
    }

    async fn set_member_test_only(
        user: CurrentUser,
        Path(id): Path<String>,
        State(state): State<MemberProtectedState>,
        Json(body): Json<SetTestOnlyIn>,
    ) -> Result<Json<Value>, WebError> {
        require_perm(&user, "member.update")?;
        let tenant = admin_tenant_filter(&user, state.tenant_scoped)?;
        let before = load_admin_member(&state.members, &id, tenant.as_deref()).await?;
        let updated = state
            .members
            .set_test_only(&id, body.test_only)
            .await
            .map_err(WebError::Internal)?;
        append_audit(
            &*state.audit,
            Some(&user.user.id),
            "member",
            Some(&id),
            "set_test_only",
            Some(member_json(&before)),
            Some(member_json(&updated)),
        )
        .await?;
        Ok(Json(json!({ "data": member_json(&updated) })))
    }

    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/members")
        .route(Method::GET, "/admin/members/{id}")
        .route(Method::POST, "/admin/members/{id}/enable")
        .route(Method::POST, "/admin/members/{id}/disable")
        .route(Method::POST, "/admin/members/{id}/test-only")
        .route(Method::POST, "/admin/members/{id}/revoke-sessions");
    let router = Router::new()
        .route("/admin/members", get(list_members))
        .route("/admin/members/{id}", get(get_member))
        .route("/admin/members/{id}/enable", post(enable_member))
        .route("/admin/members/{id}/disable", post(disable_member))
        .route("/admin/members/{id}/test-only", post(set_member_test_only))
        .route(
            "/admin/members/{id}/revoke-sessions",
            post(revoke_member_sessions),
        )
        .with_state(state);
    RouterContribution::new(router, catalog)
}
