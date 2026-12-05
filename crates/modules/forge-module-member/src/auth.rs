//! Public `/member/auth/*` routes (C-end).

use crate::store::{
    oauth_dry_run, sms_dry_run, Member, SharedMembers, SharedSmsCodes, SharedWeChatLogin,
};
use crate::SharedMemberSms;
use forge_module_messaging_api::SmsMessage;
use forge_web::{
    HandlerFn, HandlerFnBody, Headers, Inject, Json, Router, WebError,
};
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
    })
}

async fn extract_bearer(headers: &http::HeaderMap) -> Result<Option<String>, WebError> {
    let Some(raw) = headers.get(http::header::AUTHORIZATION) else {
        return Ok(None);
    };
    let s = raw.to_str().map_err(|_| WebError::Unauthorized("bad auth header".into()))?;
    let Some(token) = s.strip_prefix("Bearer ").or_else(|| s.strip_prefix("bearer ")) else {
        return Ok(None);
    };
    Ok(Some(token.trim().to_string()))
}

async fn me(
    Headers(headers): Headers,
    Inject(store): Inject<SharedMembers>,
) -> Result<Json<Value>, WebError> {
    let token = extract_bearer(&headers)
        .await?
        .ok_or_else(|| WebError::Unauthorized("missing bearer".into()))?;
    let member = store
        .resolve_session(&token)
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::Unauthorized("invalid session".into()))?;
    if member.status != "active" {
        return Err(WebError::Forbidden("member disabled".into()));
    }
    Ok(Json(json!({ "member": member_json(&member) })))
}

#[derive(Deserialize)]
struct SmsSendIn {
    mobile: String,
}

async fn sms_send(
    Inject(sms): Inject<SharedMemberSms>,
    Inject(codes): Inject<SharedSmsCodes>,
    Json(body): Json<SmsSendIn>,
) -> Result<Json<Value>, WebError> {
    let mobile = body.mobile.trim().to_string();
    if mobile.len() < 6 {
        return Err(WebError::BadRequest("invalid mobile".into()));
    }
    let code = if sms_dry_run() {
        "000000".to_string()
    } else {
        format!("{:06}", Uuid::new_v4().as_u128() % 1_000_000)
    };
    codes.put(&mobile, &code, 300).await;
    sms.send_message(&SmsMessage::plain(
        &mobile,
        format!("Forge login code: {code}"),
    ))
    .await
    .map_err(|e| WebError::Internal(e.to_string()))?;
    Ok(Json(json!({
        "ok": true,
        "dry_run": sms_dry_run(),
        "dev_hint": if sms_dry_run() {
            Some("dry-run code is 000000")
        } else {
            None
        },
    })))
}

#[derive(Deserialize)]
struct SmsLoginIn {
    mobile: String,
    code: String,
}

async fn sms_login(
    Inject(store): Inject<SharedMembers>,
    Inject(codes): Inject<SharedSmsCodes>,
    Json(body): Json<SmsLoginIn>,
) -> Result<Json<Value>, WebError> {
    let mobile = body.mobile.trim().to_string();
    let ok = codes.verify_and_consume(&mobile, body.code.trim()).await;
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
    if member.status != "active" {
        return Err(WebError::Forbidden("member disabled".into()));
    }
    let token = store
        .issue_session(&member.id, SESSION_TTL)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "token": token,
        "token_type": "Bearer",
        "member": member_json(&member),
    })))
}

#[derive(Deserialize)]
struct MnpLoginIn {
    code: String,
}

async fn wechat_mnp_login(
    Inject(store): Inject<SharedMembers>,
    Inject(wx): Inject<SharedWeChatLogin>,
    Json(body): Json<MnpLoginIn>,
) -> Result<Json<Value>, WebError> {
    if body.code.trim().is_empty() {
        return Err(WebError::BadRequest("code required".into()));
    }
    let (openid, unionid) = wx
        .mnp_login(body.code.trim())
        .await
        .map_err(WebError::Internal)?;
    let member = if let Some(u) = unionid.as_deref() {
        if let Some(m) = store
            .find_by_unionid(u)
            .await
            .map_err(WebError::Internal)?
        {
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
    let token = store
        .issue_session(&member.id, SESSION_TTL)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "token": token,
        "token_type": "Bearer",
        "member": member_json(&member),
    })))
}

#[derive(Deserialize)]
struct OaLoginIn {
    code: String,
}

async fn wechat_oa_login(
    Inject(store): Inject<SharedMembers>,
    Inject(wx): Inject<SharedWeChatLogin>,
    Json(body): Json<OaLoginIn>,
) -> Result<Json<Value>, WebError> {
    if body.code.trim().is_empty() {
        return Err(WebError::BadRequest("code required".into()));
    }
    let (openid, unionid) = wx
        .oa_login(body.code.trim())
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
                if let Some(m) = store
                    .find_by_unionid(u)
                    .await
                    .map_err(WebError::Internal)?
                {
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
    let token = store
        .issue_session(&member.id, SESSION_TTL)
        .await
        .map_err(WebError::Internal)?;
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
    Headers(headers): Headers,
    Inject(store): Inject<SharedMembers>,
    Inject(codes): Inject<SharedSmsCodes>,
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
    if !codes.verify_and_consume(&mobile, body.code.trim()).await {
        return Err(WebError::Unauthorized("invalid sms code".into()));
    }
    let updated = store
        .bind_mobile(&member.id, &mobile)
        .await
        .map_err(|e| {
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
    forge_web::Path(provider): forge_web::Path<String>,
    forge_web::Query(q): forge_web::Query<OAuthStartQuery>,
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
        "authorize_hint": format!(
            "Dry-run only: POST callback with any code. Live mode requires IdP adapter (FORGE_OAUTH_DRY_RUN=0)."
        ),
        "callback": format!("/member/auth/oauth/{provider}/callback"),
    })))
}

#[derive(Deserialize)]
struct OAuthCallbackIn {
    code: String,
    state: Option<String>,
}

async fn oauth_callback(
    forge_web::Path(provider): forge_web::Path<String>,
    Inject(store): Inject<SharedMembers>,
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
    let token = store
        .issue_session(&member.id, SESSION_TTL)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "token": token,
        "token_type": "Bearer",
        "member": member_json(&member),
        "state": body.state,
        "dry_run": true,
    })))
}

pub(crate) fn public_routes() -> Router {
    Router::new()
        .get("/member/auth/me", HandlerFn::new(me))
        .post(
            "/member/auth/sms/send",
            HandlerFnBody::new(sms_send),
        )
        .post(
            "/member/auth/sms/login",
            HandlerFnBody::new(sms_login),
        )
        .post(
            "/member/auth/wechat/mnp/login",
            HandlerFnBody::new(wechat_mnp_login),
        )
        .post(
            "/member/auth/wechat/oa/login",
            HandlerFnBody::new(wechat_oa_login),
        )
        .post(
            "/member/auth/bind/mobile",
            HandlerFnBody::new(bind_mobile),
        )
        .get(
            "/member/auth/oauth/{provider}/start",
            HandlerFn::new(oauth_start),
        )
        .post(
            "/member/auth/oauth/{provider}/callback",
            HandlerFnBody::new(oauth_callback),
        )
}

/// Admin list of members (protected).
pub(crate) fn protected_routes() -> Router {
    use forge_auth::CurrentUser;
    use forge_kernel::core::permissions_grant;
    use forge_web::Query;
    use std::collections::BTreeMap;

    async fn list_members(
        user: CurrentUser,
        Inject(store): Inject<SharedMembers>,
        Query(params): Query<BTreeMap<String, String>>,
    ) -> Result<Json<Value>, WebError> {
        if !(permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "member.read")
            || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*"))
        {
            return Err(WebError::Forbidden("missing permission".into()));
        }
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
        let (rows, total) = store
            .list_page(start, limit)
            .await
            .map_err(WebError::Internal)?;
        let data: Vec<_> = rows.iter().map(member_json).collect();
        Ok(Json(json!({ "data": data, "total": total })))
    }

    Router::new().get("/admin/members", HandlerFn::new(list_members))
}

