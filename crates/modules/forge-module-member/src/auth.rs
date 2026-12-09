//! Public `/member/auth/*` routes (C-end).

use crate::store::{
    oauth_dry_run, sms_dry_run, Member, SharedMembers, SharedSmsCodes, SharedSmsLimiter,
    SharedWeChatLogin,
};
use crate::SharedMemberSms;
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_admin_runtime::SharedAudit;
use forge_module_messaging_api::SmsMessage;
use forge_web_axum::{PublicRouterContribution, RouteCatalog, RouterContribution, WebError};
use http::{HeaderMap, Method};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

const SESSION_TTL: Duration = Duration::from_secs(30 * 24 * 3600);

fn member_json(m: &Member) -> Value {
    json!({
        "id": m.id,
        "mobile": m.mobile,
        "nickname": m.nickname,
        "avatar": m.avatar,
        "status": m.status,
        "last_login_at": m.last_login_at,
    })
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

async fn extract_bearer(headers: &http::HeaderMap) -> Result<Option<String>, WebError> {
    let Some(raw) = headers.get(http::header::AUTHORIZATION) else {
        return Ok(None);
    };
    let s = raw
        .to_str()
        .map_err(|_| WebError::Unauthorized("bad auth header".into()))?;
    let Some(token) = s
        .strip_prefix("Bearer ")
        .or_else(|| s.strip_prefix("bearer "))
    else {
        return Ok(None);
    };
    Ok(Some(token.trim().to_string()))
}

fn client_ip(headers: &http::HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            headers
                .get("x-real-ip")
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "unknown".into())
}

async fn me(
    headers: HeaderMap,
    State(store): State<SharedMembers>,
) -> Result<Json<Value>, WebError> {
    let token = extract_bearer(&headers)
        .await?
        .ok_or_else(|| WebError::Unauthorized("missing bearer".into()))?;
    let member = store
        .resolve_session(&token)
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::Unauthorized("invalid session".into()))?;
    assert_member_active(&member)?;
    Ok(Json(json!({ "member": member_json(&member) })))
}

#[derive(Deserialize)]
struct SmsSendIn {
    mobile: String,
}

async fn sms_send(
    headers: HeaderMap,
    State(sms): State<SharedMemberSms>,
    State(codes): State<SharedSmsCodes>,
    State(limiter): State<SharedSmsLimiter>,
    Json(body): Json<SmsSendIn>,
) -> Result<Json<Value>, WebError> {
    let mobile = body.mobile.trim().to_string();
    if mobile.len() < 6 {
        return Err(WebError::BadRequest("invalid mobile".into()));
    }
    let ip = client_ip(&headers);
    limiter
        .check_send(&mobile, &ip)
        .await
        .map_err(WebError::BadRequest)?;
    // Codes are never echoed in the HTTP response (even in dry-run).
    let code = format!("{:06}", Uuid::new_v4().as_u128() % 1_000_000);
    codes
        .put(&mobile, &code, 300)
        .await
        .map_err(WebError::Internal)?;
    sms.send_message(&SmsMessage::plain(
        &mobile,
        format!("Forge login code: {code}"),
    ))
    .await
    .map_err(|e| WebError::Internal(e.to_string()))?;
    Ok(Json(json!({
        "ok": true,
        "dry_run": sms_dry_run(),
    })))
}

#[derive(Deserialize)]
struct SmsLoginIn {
    mobile: String,
    code: String,
}

async fn sms_login(
    headers: HeaderMap,
    State(store): State<SharedMembers>,
    State(codes): State<SharedSmsCodes>,
    State(limiter): State<SharedSmsLimiter>,
    Json(body): Json<SmsLoginIn>,
) -> Result<Json<Value>, WebError> {
    let mobile = body.mobile.trim().to_string();
    let ip = client_ip(&headers);
    limiter
        .check_verify(&mobile, &ip)
        .await
        .map_err(WebError::BadRequest)?;
    let ok = codes
        .verify_and_consume(&mobile, body.code.trim())
        .await
        .map_err(WebError::Internal)?;
    if !ok {
        return Err(WebError::Unauthorized("invalid sms code".into()));
    }
    let member = match store
        .find_by_mobile(&mobile)
        .await
        .map_err(WebError::Internal)?
    {
        Some(m) => m,
        None => store
            .create(Some(mobile), "会员")
            .await
            .map_err(WebError::Internal)?,
    };
    let (token, member) = finish_login(&store, &member).await?;
    Ok(Json(json!({
        "token": token,
        "token_type": "Bearer",
        "member": member_json(&member),
    })))
}

#[derive(Deserialize)]
struct MnpLoginIn {
    application_id: String,
    code: String,
}

async fn wechat_mnp_login(
    State(store): State<SharedMembers>,
    State(wx): State<SharedWeChatLogin>,
    Json(body): Json<MnpLoginIn>,
) -> Result<Json<Value>, WebError> {
    if body.code.trim().is_empty() {
        return Err(WebError::BadRequest("code required".into()));
    }
    if body.application_id.trim().is_empty() {
        return Err(WebError::BadRequest("application_id required".into()));
    }
    let (openid, unionid) = wx
        .mnp_login(body.application_id.trim(), body.code.trim())
        .await
        .map_err(WebError::Internal)?;
    let member = if let Some(u) = unionid.as_deref() {
        if let Some(m) = store.find_by_unionid(u).await.map_err(WebError::Internal)? {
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
                Some(m) => m,
                None => {
                    let m = store
                        .create(None, "微信用户")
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
            Some(m) => m,
            None => {
                let m = store
                    .create(None, "微信用户")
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
    let (token, member) = finish_login(&store, &member).await?;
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
    State(store): State<SharedMembers>,
    State(wx): State<SharedWeChatLogin>,
    Json(body): Json<OaLoginIn>,
) -> Result<Json<Value>, WebError> {
    if body.code.trim().is_empty() {
        return Err(WebError::BadRequest("code required".into()));
    }
    if body.application_id.trim().is_empty() {
        return Err(WebError::BadRequest("application_id required".into()));
    }
    let (openid, unionid) = wx
        .oa_login(body.application_id.trim(), body.code.trim())
        .await
        .map_err(WebError::Internal)?;
    let member = match store
        .find_by_social("wechat_oa", &openid)
        .await
        .map_err(WebError::Internal)?
    {
        Some(m) => m,
        None => {
            if let Some(u) = unionid.as_deref() {
                if let Some(m) = store.find_by_unionid(u).await.map_err(WebError::Internal)? {
                    store
                        .bind_social(&m.id, "wechat_oa", &openid, Some(u))
                        .await
                        .map_err(WebError::Internal)?;
                    m
                } else {
                    let m = store
                        .create(None, "公众号用户")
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
                    .create(None, "公众号用户")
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
    let (token, member) = finish_login(&store, &member).await?;
    Ok(Json(json!({
        "token": token,
        "token_type": "Bearer",
        "member": member_json(&member),
    })))
}

#[derive(Deserialize)]
struct BindMobileIn {
    mobile: String,
    code: String,
}

async fn bind_mobile(
    headers: HeaderMap,
    State(store): State<SharedMembers>,
    State(codes): State<SharedSmsCodes>,
    Json(body): Json<BindMobileIn>,
) -> Result<Json<Value>, WebError> {
    let token = extract_bearer(&headers)
        .await?
        .ok_or_else(|| WebError::Unauthorized("missing bearer".into()))?;
    let member = store
        .resolve_session(&token)
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::Unauthorized("invalid session".into()))?;
    let mobile = body.mobile.trim().to_string();
    if !codes
        .verify_and_consume(&mobile, body.code.trim())
        .await
        .map_err(WebError::Internal)?
    {
        return Err(WebError::Unauthorized("invalid sms code".into()));
    }
    let updated = store.bind_mobile(&member.id, &mobile).await.map_err(|e| {
        if e.contains("already") {
            WebError::BadRequest(e)
        } else {
            WebError::Internal(e)
        }
    })?;
    Ok(Json(json!({ "member": member_json(&updated) })))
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
    Path(provider): Path<String>,
    State(store): State<SharedMembers>,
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
    // Dry-run only: treat code as stable openid. Never available when dry-run is off.
    let openid = format!("oauth_{provider}_{}", body.code.trim());
    let member = match store
        .find_by_social(&provider, &openid)
        .await
        .map_err(WebError::Internal)?
    {
        Some(m) => m,
        None => {
            let m = store
                .create(None, &format!("{provider}用户"))
                .await
                .map_err(WebError::Internal)?;
            store
                .bind_social(&m.id, &provider, &openid, None)
                .await
                .map_err(WebError::Internal)?;
            m
        }
    };
    let (token, member) = finish_login(&store, &member).await?;
    Ok(Json(json!({
        "token": token,
        "token_type": "Bearer",
        "member": member_json(&member),
        "state": body.state,
        "dry_run": true,
    })))
}

async fn logout(
    headers: HeaderMap,
    State(store): State<SharedMembers>,
) -> Result<Json<Value>, WebError> {
    let token = extract_bearer(&headers)
        .await?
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
    headers: HeaderMap,
    State(store): State<SharedMembers>,
    Json(body): Json<ProfileIn>,
) -> Result<Json<Value>, WebError> {
    let token = extract_bearer(&headers)
        .await?
        .ok_or_else(|| WebError::Unauthorized("missing bearer".into()))?;
    let member = store
        .resolve_session(&token)
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::Unauthorized("invalid session".into()))?;
    assert_member_active(&member)?;
    if body.nickname.is_none() && body.avatar.is_none() {
        return Err(WebError::BadRequest("nickname or avatar required".into()));
    }
    let updated = store
        .update_profile(&member.id, body.nickname, body.avatar)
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
    pub sms: SharedMemberSms,
    pub codes: SharedSmsCodes,
    pub limiter: SharedSmsLimiter,
    pub wechat: SharedWeChatLogin,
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
member_pub_from_ref!(sms, SharedMemberSms);
member_pub_from_ref!(codes, SharedSmsCodes);
member_pub_from_ref!(limiter, SharedSmsLimiter);
member_pub_from_ref!(wechat, SharedWeChatLogin);

/// Public `/member/auth/*` routes (state already applied).
pub fn public_routes(state: MemberPublicState) -> PublicRouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/member/auth/me")
        .route(Method::POST, "/member/auth/logout")
        .route(Method::POST, "/member/auth/profile")
        .route(Method::POST, "/member/auth/sms/send")
        .route(Method::POST, "/member/auth/sms/login")
        .route(Method::POST, "/member/auth/wechat/mnp/login")
        .route(Method::POST, "/member/auth/wechat/oa/login")
        .route(Method::POST, "/member/auth/bind/mobile")
        .route(Method::GET, "/member/auth/oauth/{provider}/start")
        .route(Method::POST, "/member/auth/oauth/{provider}/callback");
    let router = Router::new()
        .route("/member/auth/me", get(me))
        .route("/member/auth/logout", post(logout))
        .route("/member/auth/profile", post(update_profile))
        .route("/member/auth/sms/send", post(sms_send))
        .route("/member/auth/sms/login", post(sms_login))
        .route("/member/auth/wechat/mnp/login", post(wechat_mnp_login))
        .route("/member/auth/wechat/oa/login", post(wechat_oa_login))
        .route("/member/auth/bind/mobile", post(bind_mobile))
        .route("/member/auth/oauth/{provider}/start", get(oauth_start))
        .route(
            "/member/auth/oauth/{provider}/callback",
            post(oauth_callback),
        )
        .with_state(state);
    PublicRouterContribution::new(router, catalog)
}

#[derive(Clone)]
pub struct MemberProtectedState {
    pub members: SharedMembers,
    pub audit: SharedAudit,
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

/// Admin member list / detail / enable / disable / revoke (state already applied).
pub fn protected_routes(state: MemberProtectedState) -> RouterContribution {
    use axum::extract::{Path, Query};
    use forge_admin_runtime::{append_audit, SharedAudit};
    use forge_auth::CurrentUser;
    use forge_kernel::core::permissions_grant;
    use std::collections::BTreeMap;

    fn require_perm(user: &CurrentUser, code: &str) -> Result<(), WebError> {
        if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
            || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
        {
            Ok(())
        } else {
            Err(WebError::Forbidden("missing permission".into()))
        }
    }

    async fn list_members(
        user: CurrentUser,
        State(store): State<SharedMembers>,
        Query(params): Query<BTreeMap<String, String>>,
    ) -> Result<Json<Value>, WebError> {
        require_perm(&user, "member.read")?;
        let start = params
            .get("_start")
            .or_else(|| params.get("start"))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0u64);
        let limit = params
            .get("_limit")
            .or_else(|| params.get("pageSize"))
            .and_then(|s| s.parse().ok())
            .unwrap_or(20u64)
            .clamp(1, 100);
        let q = params
            .get("q")
            .map(|s| s.as_str())
            .filter(|s| !s.trim().is_empty());
        let status = params
            .get("status")
            .map(|s| s.as_str())
            .filter(|s| !s.trim().is_empty());
        let (rows, total) = store
            .list_page(start, limit, q, status)
            .await
            .map_err(WebError::Internal)?;
        let data: Vec<_> = rows.iter().map(member_json).collect();
        Ok(Json(json!({ "data": data, "total": total })))
    }

    async fn get_member(
        user: CurrentUser,
        Path(id): Path<String>,
        State(store): State<SharedMembers>,
    ) -> Result<Json<Value>, WebError> {
        require_perm(&user, "member.read")?;
        let member = store
            .get(&id)
            .await
            .map_err(WebError::Internal)?
            .ok_or(WebError::NotFound)?;
        Ok(Json(json!({ "data": member_json(&member) })))
    }

    async fn disable_member(
        user: CurrentUser,
        Path(id): Path<String>,
        State(store): State<SharedMembers>,
        State(audit): State<SharedAudit>,
    ) -> Result<Json<Value>, WebError> {
        require_perm(&user, "member.update")?;
        let before = store
            .get(&id)
            .await
            .map_err(WebError::Internal)?
            .ok_or(WebError::NotFound)?;
        let member = store
            .set_status(&id, "disabled")
            .await
            .map_err(WebError::Internal)?;
        let revoked = store
            .revoke_sessions(&id)
            .await
            .map_err(WebError::Internal)?;
        append_audit(
            &*audit,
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
        State(store): State<SharedMembers>,
        State(audit): State<SharedAudit>,
    ) -> Result<Json<Value>, WebError> {
        require_perm(&user, "member.update")?;
        let before = store
            .get(&id)
            .await
            .map_err(WebError::Internal)?
            .ok_or(WebError::NotFound)?;
        let member = store
            .set_status(&id, "active")
            .await
            .map_err(WebError::Internal)?;
        append_audit(
            &*audit,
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
        State(store): State<SharedMembers>,
        State(audit): State<SharedAudit>,
    ) -> Result<Json<Value>, WebError> {
        require_perm(&user, "member.update")?;
        let before = store
            .get(&id)
            .await
            .map_err(WebError::Internal)?
            .ok_or(WebError::NotFound)?;
        let revoked = store
            .revoke_sessions(&id)
            .await
            .map_err(WebError::Internal)?;
        append_audit(
            &*audit,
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

    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/members")
        .route(Method::GET, "/admin/members/{id}")
        .route(Method::POST, "/admin/members/{id}/enable")
        .route(Method::POST, "/admin/members/{id}/disable")
        .route(Method::POST, "/admin/members/{id}/revoke-sessions");
    let router = Router::new()
        .route("/admin/members", get(list_members))
        .route("/admin/members/{id}", get(get_member))
        .route("/admin/members/{id}/enable", post(enable_member))
        .route("/admin/members/{id}/disable", post(disable_member))
        .route(
            "/admin/members/{id}/revoke-sessions",
            post(revoke_member_sessions),
        )
        .with_state(state);
    RouterContribution::new(router, catalog)
}
