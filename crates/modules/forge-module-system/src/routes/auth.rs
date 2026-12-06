//! Auth routes: login, me, logout, change password, locale.

use super::{
    mfa, public_user, SharedCaptchas, SharedCatalog, SharedHasher, SharedSessions, SharedUsers,
};
use crate::captcha::{CaptchaChallenge, CAPTCHA_TTL_SECS, PASS_MARK};
use crate::catalog::LoginLogRecord;
use crate::enterprise_auth::{SharedMfaPending, SharedTotpStore};
use forge_auth::{
    clear_session_cookie, set_session_cookie, unix_now, AuthGateway, CurrentUser, SharedAuth,
};
use forge_web::{Inject, Json, PeerAddr, WebError, WebResponse};
use http::StatusCode;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

/// Bundled MFA seams for login (keeps HandlerFnBody arity ≤ 6).
pub struct LoginMfaDeps {
    pub totp: SharedTotpStore,
    pub pending: SharedMfaPending,
    pub sessions: SharedSessions,
}

pub type SharedLoginMfa = Arc<LoginMfaDeps>;

#[derive(Deserialize)]
pub(super) struct LoginIn {
    username: String,
    password: String,
    entry: Option<String>,
    captcha_id: Option<String>,
    captcha_code: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct CaptchaVerifyIn {
    id: String,
    offset: i32,
}

/// Announces whether the login form must include a captcha (public).
pub(super) async fn login_config(
    Inject(captchas): Inject<SharedCaptchas>,
) -> Result<Json<Value>, WebError> {
    Ok(Json(json!({ "captcha_required": captchas.required })))
}

/// Issues a single-use slider captcha (public; behind the login rate limit).
pub(super) async fn captcha(
    Inject(captchas): Inject<SharedCaptchas>,
) -> Result<Json<Value>, WebError> {
    let challenge = crate::new_slider_challenge()
        .ok_or_else(|| WebError::Internal("captcha render failed".into()))?;
    let id = Uuid::new_v4().to_string();
    let expires_at = unix_now() + CAPTCHA_TTL_SECS;
    captchas
        .store
        .save(CaptchaChallenge {
            id: id.clone(),
            code: challenge.answer_x.to_string(),
            expires_at_unix: expires_at,
        })
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "id": id,
        "kind": "slider",
        "background_base64": challenge.background_base64,
        "piece_base64": challenge.piece_base64,
        "piece_y": challenge.piece_y,
        "width": challenge.width,
        "height": challenge.height,
        "piece_size": challenge.piece_size,
        "expires_at": expires_at,
    })))
}

/// Validate slider offset and mint a one-time login ticket (public).
pub(super) async fn captcha_verify(
    Inject(captchas): Inject<SharedCaptchas>,
    Json(input): Json<CaptchaVerifyIn>,
) -> Result<Json<Value>, WebError> {
    let now = unix_now();
    let expected = captchas
        .store
        .consume(&input.id, now)
        .await
        .map_err(WebError::Internal)?;
    let Some(expected) = expected else {
        return Ok(Json(json!({ "ok": false, "reason": "expired" })));
    };
    if !crate::verify_slider_code(&expected, &input.offset.to_string()) {
        return Ok(Json(json!({ "ok": false, "reason": "mismatch" })));
    }
    let ticket = Uuid::new_v4().to_string();
    captchas
        .store
        .save(CaptchaChallenge {
            id: ticket.clone(),
            code: PASS_MARK.to_string(),
            expires_at_unix: now + CAPTCHA_TTL_SECS,
        })
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true, "ticket": ticket })))
}

pub(super) async fn login(
    Inject(auth): Inject<SharedAuth>,
    Inject(catalog): Inject<SharedCatalog>,
    Inject(captchas): Inject<SharedCaptchas>,
    Inject(mfa): Inject<SharedLoginMfa>,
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
                .is_some_and(|expected| {
                    expected == PASS_MARK || crate::verify_slider_code(&expected, code)
                }),
            _ => false,
        };
        if !valid {
            forge_web::record_domain_failure(forge_web::DOMAIN_LOGIN);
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
            let totp_on = mfa
                .totp
                .is_enabled(&session.user_id)
                .await
                .map_err(WebError::Internal)?;
            if totp_on {
                // Password ok but MFA required — drop the premature session.
                let _ = mfa.sessions.delete(&session.session_id).await;
                let factors = vec!["totp".into()];
                let ticket = mfa::issue_pending_for_login(
                    &mfa.pending,
                    session.user_id.clone(),
                    client_ip,
                    factors.clone(),
                )
                .await
                .map_err(WebError::Internal)?;
                let _ = catalog
                    .append_login_log(LoginLogRecord {
                        id: Uuid::new_v4().to_string(),
                        username: input.username,
                        user_id: Some(session.user_id),
                        success: false,
                        message: "mfa_required".into(),
                        at_unix: unix_now(),
                        entry: input.entry,
                    })
                    .await;
                return WebResponse::json(
                    StatusCode::OK,
                    &json!({
                        "mfa_required": true,
                        "pending_token": ticket.token,
                        "factors": factors,
                    }),
                );
            }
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
            forge_web::record_domain_failure(forge_web::DOMAIN_LOGIN);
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
        return Err(WebError::InvalidCredentials);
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
pub(super) struct ReauthIn {
    password: String,
}

/// Shared password check for lock-screen reauth (and tests).
fn verify_account_password(
    stored_hash: &str,
    hasher: &dyn forge_auth::PasswordHasher,
    password: &str,
) -> Result<(), WebError> {
    let ok = hasher
        .verify(password, stored_hash)
        .map_err(WebError::from)?;
    if !ok {
        return Err(WebError::InvalidCredentials);
    }
    Ok(())
}

/// Verify the current user's password without rotating the session cookie.
/// Used by the admin lock screen.
pub(super) async fn reauth(
    user: CurrentUser,
    Inject(users): Inject<SharedUsers>,
    Inject(hasher): Inject<SharedHasher>,
    Json(input): Json<ReauthIn>,
) -> Result<Json<Value>, WebError> {
    let account = users
        .find_by_id(&user.user.id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    // Inject<SharedHasher> → Arc<Arc<dyn PasswordHasher>>; double-deref to the trait object.
    verify_account_password(&account.password, &**hasher, &input.password)?;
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

#[cfg(test)]
mod reauth_tests {
    use super::verify_account_password;
    use forge_auth::plaintext_hasher;
    use forge_web::WebError;

    #[test]
    fn reauth_accepts_matching_password() {
        let hasher = plaintext_hasher();
        let hashed = hasher.hash("secret").expect("hash");
        verify_account_password(&hashed, hasher.as_ref(), "secret").expect("ok");
    }

    #[test]
    fn reauth_rejects_wrong_password() {
        let hasher = plaintext_hasher();
        let hashed = hasher.hash("secret").expect("hash");
        let err = verify_account_password(&hashed, hasher.as_ref(), "nope").expect_err("must fail");
        assert!(matches!(err, WebError::InvalidCredentials));
    }
}
