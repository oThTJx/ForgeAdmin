//! Auth routes: login, me, logout, change password, locale.

use super::PeerAddr;
use super::{
    mfa, public_user, return_session_token, SecureSessionCookie, SharedCaptchas, SharedCatalog,
    SharedHasher, SharedSessions, SharedUsers, TrustForwarded,
};
use crate::captcha::{CaptchaChallenge, CAPTCHA_TTL_SECS, PASS_MARK};
use crate::catalog::LoginLogRecord;
use crate::enterprise_auth::SharedTotpStore;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use forge_auth::{clear_session_cookie, set_session_cookie, unix_now, CurrentUser, SharedAuth};
use forge_module_system_api::SharedLoginMfa;
use forge_web_axum::{record_domain_failure, WebError, DOMAIN_LOGIN};
use http::StatusCode;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

fn json_response(status: StatusCode, value: &Value) -> Result<Response, WebError> {
    Ok((status, axum::Json(value.clone())).into_response())
}

fn json_response_with_cookie(
    status: StatusCode,
    value: &Value,
    cookie: http::HeaderValue,
) -> Result<Response, WebError> {
    let mut headers = http::HeaderMap::new();
    headers.insert(http::header::SET_COOKIE, cookie);
    Ok((status, headers, axum::Json(value.clone())).into_response())
}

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
    State(captchas): State<SharedCaptchas>,
) -> Result<Json<Value>, WebError> {
    Ok(Json(json!({ "captcha_required": captchas.required })))
}

/// Issues a single-use slider captcha (public; behind the login rate limit).
pub(super) async fn captcha(
    State(captchas): State<SharedCaptchas>,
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
    State(captchas): State<SharedCaptchas>,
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
    State(auth): State<SharedAuth>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(captchas): State<SharedCaptchas>,
    State(mfa): State<SharedLoginMfa>,
    State(cookie): State<SecureSessionCookie>,
    State(trust): State<TrustForwarded>,
    PeerAddr(peer): PeerAddr,
    headers: http::HeaderMap,
    Json(input): Json<LoginIn>,
) -> Result<Response, WebError> {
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
            record_domain_failure(DOMAIN_LOGIN);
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
    let client_ip = super::client_ip(&headers, peer, trust.0);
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
            let account = users
                .find_by_id(&session.user_id)
                .await
                .map_err(WebError::from)?;
            let Some(account) = account else {
                let _ = auth.logout(&session.session_id).await;
                record_domain_failure(DOMAIN_LOGIN);
                return Err(WebError::Forbidden("account_missing".into()));
            };
            let platform_admin = forge_kernel::core::permissions_grant(
                account.permissions.iter().map(String::as_str),
                "*",
            );
            if !platform_admin {
                if let Some(tenant) = account.attrs.get(forge_kernel::core::TENANT_ATTR) {
                    if catalog
                        .get_tenant(tenant.to_string())
                        .await
                        .map_err(WebError::Internal)?
                        .is_some_and(|record| {
                            record.status == crate::catalog::TenantStatus::Disabled
                        })
                    {
                        let _ = auth.logout(&session.session_id).await;
                        record_domain_failure(DOMAIN_LOGIN);
                        return Err(WebError::Forbidden("tenant_disabled".into()));
                    }
                }
            }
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
                return json_response(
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
            let mut body = json!({ "expires_at": session.expires_at_unix });
            if return_session_token(&headers) {
                body["token"] = json!(session.session_id);
            }
            json_response_with_cookie(
                StatusCode::OK,
                &body,
                set_session_cookie(&session.session_id, max_age, cookie.0),
            )
        }
        Err(e) => {
            record_domain_failure(DOMAIN_LOGIN);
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
    State(catalog): State<SharedCatalog>,
    State(tenant_scope): State<crate::tenant::SharedTenantScope>,
) -> Result<Json<Value>, WebError> {
    let extra = catalog
        .get_user_extra(user.user.id.clone())
        .await
        .map_err(WebError::Internal)?;
    let mut body = public_user(&user.user, &extra);
    if let Some(obj) = body.as_object_mut() {
        obj.insert(
            "tenant_mode".into(),
            json!(if tenant_scope.required {
                "required"
            } else {
                "off"
            }),
        );
    }
    Ok(Json(body))
}

pub(super) async fn logout(
    user: CurrentUser,
    State(auth): State<SharedAuth>,
    State(cookie): State<SecureSessionCookie>,
) -> Result<Response, WebError> {
    auth.logout(&user.session_id)
        .await
        .map_err(WebError::from)?;
    json_response_with_cookie(
        StatusCode::OK,
        &json!({ "ok": true }),
        clear_session_cookie(cookie.0),
    )
}

#[derive(Deserialize)]
pub(super) struct ChangePasswordIn {
    old_password: String,
    new_password: String,
}

pub(super) async fn change_password(
    user: CurrentUser,
    State(users): State<SharedUsers>,
    State(hasher): State<SharedHasher>,
    State(sessions): State<SharedSessions>,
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
    State(users): State<SharedUsers>,
    State(hasher): State<SharedHasher>,
    Json(input): Json<ReauthIn>,
) -> Result<Json<Value>, WebError> {
    let account = users
        .find_by_id(&user.user.id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    // SharedHasher is Arc<Arc<dyn PasswordHasher>>; double-deref to the trait object.
    verify_account_password(&account.password, &*hasher, &input.password)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub(super) struct LocaleIn {
    locale: String,
}

pub(super) async fn set_locale(
    user: CurrentUser,
    State(users): State<SharedUsers>,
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
    use super::{login, LoginIn, PeerAddr};
    use crate::captcha::{CaptchaSettings, MemoryCaptchaStore};
    use crate::catalog::MemoryCatalog;
    use crate::enterprise_auth::{
        MemoryMfaPendingStore, MemoryTotpStore, MemoryWebAuthnCredStore, WebAuthnCredStore,
    };
    use crate::routes::{SecureSessionCookie, TrustForwarded};
    use crate::routes::{SharedCaptchas, SharedCatalog};
    use axum::body::to_bytes;
    use axum::extract::State;
    use axum::response::Response;
    use axum::Json;
    use forge_auth::{
        plaintext_hasher, shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory,
        UserAccount, UserStatus, WebAuthnCredential,
    };
    use forge_kernel::core::AttrMap;
    use forge_module_system_api::{LoginMfaDeps, SharedLoginMfa};
    use std::sync::Arc;

    async fn body_json(resp: Response) -> serde_json::Value {
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.expect("body");
        serde_json::from_slice(&bytes).expect("json body")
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
            State(shared_auth(auth)),
            State(catalog),
            State(users.clone() as super::SharedUsers),
            State(captchas),
            State(mfa),
            State(SecureSessionCookie(false)),
            State(TrustForwarded(false)),
            PeerAddr(None),
            http::HeaderMap::new(),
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

        let body = body_json(resp).await;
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
    use forge_web_axum::WebError;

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
