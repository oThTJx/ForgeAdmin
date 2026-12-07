//! Auth routes: login, me, logout, change password, locale.

use super::{
    mfa, public_user, SharedCaptchas, SharedCatalog, SharedHasher, SharedSessions, SharedUsers,
};
use crate::captcha::{CaptchaChallenge, CAPTCHA_TTL_SECS, PASS_MARK};
use crate::catalog::LoginLogRecord;
use crate::enterprise_auth::SharedTotpStore;
use forge_auth::{
    clear_session_cookie, set_session_cookie, unix_now, AuthGateway, CurrentUser, SharedAuth,
};
use forge_web::{Inject, Json, PeerAddr, WebError, WebResponse};
use http::StatusCode;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use forge_module_system_api::SharedLoginMfa;

/// Recovery is a login factor only when the confirmed TOTP account still has codes.
async fn totp_has_recovery_codes(totp: &SharedTotpStore, user_id: &str) -> Result<bool, WebError> {
    let account = totp.get(user_id).await.map_err(WebError::Internal)?;
    Ok(account.is_some_and(|a| !a.recovery_hashes.is_empty()))
}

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
            let webauthn_on = mfa
                .webauthn_creds
                .list_for_user(&session.user_id)
                .await
                .map_err(WebError::Internal)?
                .into_iter()
                .any(|c| !c.revoked);
            let mut factors = Vec::new();
            if webauthn_on {
                factors.push("webauthn".into());
            }
            if totp_on {
                factors.push("totp".into());
                if totp_has_recovery_codes(&mfa.totp, &session.user_id).await? {
                    factors.push("recovery".into());
                }
            }
            if !factors.is_empty() {
                // Password ok but MFA required — drop the premature session.
                let _ = mfa.sessions.delete(&session.session_id).await;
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
mod login_mfa_gate_tests {
    use super::{login, LoginIn};
    use crate::captcha::{CaptchaSettings, MemoryCaptchaStore};
    use crate::catalog::MemoryCatalog;
    use crate::enterprise_auth::{
        MemoryMfaPendingStore, MemoryTotpStore, MemoryWebAuthnCredStore, WebAuthnCredStore,
    };
    use crate::routes::{SharedCaptchas, SharedCatalog};
    use forge_auth::{
        plaintext_hasher, shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory,
        UserAccount, UserStatus, WebAuthnCredential,
    };
    use forge_kernel::core::AttrMap;
    use forge_module_system_api::{LoginMfaDeps, SharedLoginMfa};
    use forge_web::{Inject, Json, PeerAddr, ResponseBody, WebResponse};
    use std::sync::Arc;

    fn body_json(resp: &WebResponse) -> serde_json::Value {
        match &resp.body {
            ResponseBody::Bytes(bytes) => serde_json::from_slice(bytes).expect("json body"),
            other => panic!("expected bytes body, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn login_requires_mfa_when_only_webauthn_enrolled() {
        let users = Arc::new(MemoryUserDirectory::new());
        let sessions = Arc::new(MemorySessionStore::new());
        let hasher = plaintext_hasher();
        let auth = AuthService::new(users.clone(), sessions.clone()).with_hasher(hasher.clone());
        let user_id = "user-webauthn";
        users
            .upsert(UserAccount {
                id: user_id.into(),
                username: "ada".into(),
                password: hasher.hash("secret").expect("hash"),
                status: UserStatus::Active,
                permissions: vec![],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),
            })
            .await
            .expect("save user");

        let creds = Arc::new(MemoryWebAuthnCredStore::new());
        creds
            .save(WebAuthnCredential {
                id: "cred-1".into(),
                user_id: user_id.into(),
                public_key: vec![1, 2, 3],
                sign_count: 0,
                origin: "http://127.0.0.1".into(),
                revoked: false,
            })
            .await
            .expect("save cred");

        let mfa: SharedLoginMfa = Arc::new(LoginMfaDeps {
            totp: Arc::new(MemoryTotpStore::new()),
            pending: Arc::new(MemoryMfaPendingStore::new()),
            sessions: sessions.clone(),
            webauthn_creds: creds,
        });
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let captchas: SharedCaptchas = Arc::new(CaptchaSettings::new(
            Arc::new(MemoryCaptchaStore::new()),
            false,
        ));

        let resp = login(
            Inject(Arc::new(shared_auth(auth))),
            Inject(Arc::new(catalog)),
            Inject(Arc::new(captchas)),
            Inject(Arc::new(mfa)),
            PeerAddr(None),
            Json(LoginIn {
                username: "ada".into(),
                password: "secret".into(),
                entry: None,
                captcha_id: None,
                captcha_code: None,
            }),
        )
        .await
        .expect("login");

        let body = body_json(&resp);
        assert_eq!(body["mfa_required"], true);
        let factors = body["factors"].as_array().expect("factors array");
        assert_eq!(factors, &vec![serde_json::json!("webauthn")]);
        assert!(factors
            .iter()
            .all(|factor| factor != "totp" && factor != "recovery"));
    }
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
