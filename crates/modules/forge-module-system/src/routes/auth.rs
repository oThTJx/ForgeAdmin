//! Auth routes: login, me, logout, change password, locale.

use super::{
    public_user, SharedCaptchas, SharedCatalog, SharedHasher, SharedSessions, SharedUsers,
};
use crate::captcha::{CaptchaChallenge, CAPTCHA_TTL_SECS};
use crate::catalog::LoginLogRecord;
use forge_auth::{
    clear_session_cookie, set_session_cookie, unix_now, AuthGateway, CurrentUser, SharedAuth,
};
use forge_web::{Inject, Json, PeerAddr, WebError, WebResponse};
use http::StatusCode;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Deserialize)]
pub(super) struct LoginIn {
    username: String,
    password: String,
    entry: Option<String>,
    captcha_id: Option<String>,
    captcha_code: Option<String>,
}

/// Announces whether the login form must include a captcha (public).
pub(super) async fn login_config(
    Inject(captchas): Inject<SharedCaptchas>,
) -> Result<Json<Value>, WebError> {
    Ok(Json(json!({ "captcha_required": captchas.required })))
}

/// Issues a single-use captcha challenge (public; behind the login rate limit).
pub(super) async fn captcha(
    Inject(captchas): Inject<SharedCaptchas>,
) -> Result<Json<Value>, WebError> {
    let (code, image_base64) =
        crate::new_challenge().ok_or_else(|| WebError::Internal("captcha render failed".into()))?;
    let id = Uuid::new_v4().to_string();
    let expires_at = unix_now() + CAPTCHA_TTL_SECS;
    captchas
        .store
        .save(CaptchaChallenge {
            id: id.clone(),
            code,
            expires_at_unix: expires_at,
        })
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "id": id,
        "image_base64": image_base64,
        "expires_at": expires_at,
    })))
}

pub(super) async fn login(
    Inject(auth): Inject<SharedAuth>,
    Inject(catalog): Inject<SharedCatalog>,
    Inject(captchas): Inject<SharedCaptchas>,
    PeerAddr(peer): PeerAddr,
    Json(input): Json<LoginIn>,
) -> Result<WebResponse, WebError> {
    if captchas.required {
        let valid = match (input.captcha_id.as_deref(), input.captcha_code.as_deref()) {
            (Some(id), Some(code)) if !code.trim().is_empty() => captchas
                .store
                .consume(id, unix_now())
                .await
                .map_err(WebError::Internal)?
                .is_some_and(|expected| expected.eq_ignore_ascii_case(code.trim())),
            _ => false,
        };
        if !valid {
            let _ = catalog
                .append_login_log(LoginLogRecord {
                    id: Uuid::new_v4().to_string(),
                    username: input.username,
                    user_id: None,
                    success: false,
                    message: "captcha invalid".into(),
                    at_unix: unix_now(),
                    entry: input.entry,
                })
                .await;
            return Err(WebError::BadRequest("captcha invalid".into()));
        }
    }
    let client_ip = peer.map(|addr| addr.ip().to_string());
    match auth
        .login_with_context(
            &input.username,
            &input.password,
            input.entry.as_deref(),
            client_ip.as_deref(),
        )
        .await
    {
        Ok(session) => {
            let _ = catalog
                .append_login_log(LoginLogRecord {
                    id: Uuid::new_v4().to_string(),
                    username: input.username,
                    user_id: Some(session.user_id.clone()),
                    success: true,
                    message: "ok".into(),
                    at_unix: unix_now(),
                    entry: session.entry_id.clone(),
                })
                .await;
            let max_age = session
                .expires_at_unix
                .map(|exp| exp.saturating_sub(unix_now()))
                .unwrap_or(60 * 60 * 12);
            let mut resp = WebResponse::json(
                StatusCode::OK,
                &json!({
                    // Token still returned for M2M / CLI; SPA uses HttpOnly cookie.
                    "token": session.session_id,
                    "expires_at": session.expires_at_unix,
                }),
            )?;
            resp.headers.insert(
                http::header::SET_COOKIE,
                set_session_cookie(&session.session_id, max_age),
            );
            Ok(resp)
        }
        Err(e) => {
            let _ = catalog
                .append_login_log(LoginLogRecord {
                    id: Uuid::new_v4().to_string(),
                    username: input.username,
                    user_id: None,
                    success: false,
                    message: e.to_string(),
                    at_unix: unix_now(),
                    entry: input.entry,
                })
                .await;
            Err(WebError::from(e))
        }
    }
}

pub(super) async fn me(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    let extra = catalog
        .get_user_extra(user.user.id.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(public_user(&user.user, &extra)))
}

pub(super) async fn logout(
    user: CurrentUser,
    Inject(auth): Inject<dyn AuthGateway>,
) -> Result<WebResponse, WebError> {
    auth.logout(&user.session_id)
        .await
        .map_err(WebError::from)?;
    let mut resp = WebResponse::json(StatusCode::OK, &json!({ "ok": true }))?;
    resp.headers
        .insert(http::header::SET_COOKIE, clear_session_cookie());
    Ok(resp)
}

#[derive(Deserialize)]
pub(super) struct ChangePasswordIn {
    old_password: String,
    new_password: String,
}

pub(super) async fn change_password(
    user: CurrentUser,
    Inject(users): Inject<SharedUsers>,
    Inject(hasher): Inject<SharedHasher>,
    Inject(sessions): Inject<SharedSessions>,
    Json(input): Json<ChangePasswordIn>,
) -> Result<Json<Value>, WebError> {
    let mut account = users
        .find_by_id(&user.user.id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    let ok = hasher
        .verify(&input.old_password, &account.password)
        .map_err(WebError::from)?;
    if !ok {
        return Err(WebError::Unauthorized("bad password".into()));
    }
    forge_auth::validate_password(&input.new_password).map_err(WebError::BadRequest)?;
    account.password = hasher.hash(&input.new_password).map_err(WebError::from)?;
    users.save(account).await.map_err(WebError::from)?;
    // Keep the active change-password session; drop every other one.
    let _ = sessions
        .revoke_user_except(&user.user.id, Some(&user.session_id))
        .await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub(super) struct LocaleIn {
    locale: String,
}

pub(super) async fn set_locale(
    user: CurrentUser,
    Inject(users): Inject<SharedUsers>,
    Json(input): Json<LocaleIn>,
) -> Result<Json<Value>, WebError> {
    let locale = match input.locale.as_str() {
        "zh-CN" | "en-US" => input.locale,
        _ => return Err(WebError::BadRequest("unsupported locale".into())),
    };
    let mut account = users
        .find_by_id(&user.user.id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    account.locale = locale;
    users.save(account).await.map_err(WebError::from)?;
    Ok(Json(json!({ "ok": true })))
}
