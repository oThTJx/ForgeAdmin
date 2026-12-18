//! TOTP / WebAuthn MFA enroll + login challenge.

use super::{return_session_token, PeerAddr, SecureSessionCookie, TrustForwarded};
use super::{SharedCatalog, SharedHasher, SharedSessions, SharedUsers};
use crate::enterprise_auth::{
    SharedMfaPending, SharedTotpStore, SharedWebAuthnCreds, MFA_PENDING_TTL_SECS,
};
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::Json;
use forge_auth::{
    expiry_from_ttl, new_session_id, set_session_cookie, unix_now, AssertionFinish, CurrentUser,
    RegistrationFinish, SessionRecord, TotpVerifier, WebAuthnAssertionRequest,
    WebAuthnRegistration, WebAuthnService, WebAuthnTestAuthenticator,
};
use forge_kernel::is_loopback_bind;
use forge_web_axum::WebError;
use http::StatusCode;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

pub type SharedTotpVerifier = Arc<TotpVerifier>;
pub type SharedWebAuthn = Arc<WebAuthnService>;

const DEFAULT_SESSION_TTL: Duration = Duration::from_secs(60 * 60 * 12);

fn json_response_with_cookie(
    status: StatusCode,
    value: &Value,
    cookie: http::HeaderValue,
) -> Result<Response, WebError> {
    let mut headers = http::HeaderMap::new();
    headers.insert(http::header::SET_COOKIE, cookie);
    Ok((status, headers, axum::Json(value.clone())).into_response())
}

#[derive(Deserialize)]
pub(super) struct TotpConfirmIn {
    code: String,
}

#[derive(Deserialize)]
pub(super) struct TotpDisableIn {
    password: Option<String>,
    code: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct MfaChallengeIn {
    pending_token: String,
    code: Option<String>,
    recovery_code: Option<String>,
}

pub(super) async fn totp_enroll(
    user: CurrentUser,
    State(store): State<SharedTotpStore>,
    State(verifier): State<SharedTotpVerifier>,
) -> Result<Json<Value>, WebError> {
    if store
        .is_enabled(&user.user.id)
        .await
        .map_err(WebError::Internal)?
    {
        return Err(WebError::BadRequest("totp already enabled".into()));
    }
    let enrollment = verifier
        .enroll(&user.user.username)
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    store
        .save(&user.user.id, enrollment.account)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "otpauth_uri": enrollment.otpauth_uri,
        "recovery_codes": enrollment.recovery_codes,
        "pending": true,
    })))
}

pub(super) async fn totp_confirm(
    user: CurrentUser,
    State(store): State<SharedTotpStore>,
    State(verifier): State<SharedTotpVerifier>,
    Json(input): Json<TotpConfirmIn>,
) -> Result<Json<Value>, WebError> {
    let mut account = store
        .get(&user.user.id)
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::BadRequest("enroll first".into()))?;
    verifier
        .verify(&mut account, &input.code)
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    store
        .confirm(&user.user.id, account)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true, "enabled": true })))
}

pub(super) async fn totp_disable(
    user: CurrentUser,
    State(store): State<SharedTotpStore>,
    State(verifier): State<SharedTotpVerifier>,
    State(users): State<SharedUsers>,
    State(hasher): State<SharedHasher>,
    Json(input): Json<TotpDisableIn>,
) -> Result<Json<Value>, WebError> {
    let mut account = store
        .get(&user.user.id)
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::BadRequest("totp not enabled".into()))?;
    let mut ok = false;
    if let Some(code) = input.code.as_deref() {
        ok = verifier.verify(&mut account, code).is_ok();
    }
    if !ok {
        if let Some(pw) = input.password.as_deref() {
            let account_user = users
                .find_by_id(&user.user.id)
                .await
                .map_err(WebError::from)?
                .ok_or(WebError::NotFound)?;
            ok = hasher
                .verify(pw, &account_user.password)
                .map_err(WebError::from)?;
        }
    }
    if !ok {
        return Err(WebError::Unauthorized("verify failed".into()));
    }
    store
        .delete(&user.user.id)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn mfa_status(
    user: CurrentUser,
    State(totp): State<SharedTotpStore>,
    State(creds): State<SharedWebAuthnCreds>,
) -> Result<Json<Value>, WebError> {
    let totp_on = totp
        .is_enabled(&user.user.id)
        .await
        .map_err(WebError::Internal)?;
    let keys = creds
        .list_for_user(&user.user.id)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "totp": totp_on,
        "webauthn_count": keys.len(),
        "webauthn": keys.iter().map(|k| json!({
            "id": k.id,
            "sign_count": k.sign_count,
            "origin": k.origin,
        })).collect::<Vec<_>>(),
    })))
}

pub(super) async fn mfa_challenge(
    State(pending): State<SharedMfaPending>,
    State(totp): State<SharedTotpStore>,
    State(verifier): State<SharedTotpVerifier>,
    State(users): State<SharedUsers>,
    State(sessions): State<SharedSessions>,
    State(catalog): State<SharedCatalog>,
    State(products): State<crate::SharedProductRegistry>,
    State(cookie): State<SecureSessionCookie>,
    State(trust): State<TrustForwarded>,
    PeerAddr(peer): PeerAddr,
    headers: http::HeaderMap,
    Json(input): Json<MfaChallengeIn>,
) -> Result<Response, WebError> {
    let client_ip = super::client_ip(&headers, peer, trust.0);
    let ticket = pending
        .consume(&input.pending_token, unix_now(), client_ip.as_deref())
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::Unauthorized("mfa pending expired".into()))?;

    let mut account = totp
        .get(&ticket.user_id)
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::Unauthorized("mfa not configured".into()))?;

    let verified = if let Some(code) = input.code.as_deref() {
        verifier.verify(&mut account, code).is_ok()
    } else if let Some(rc) = input.recovery_code.as_deref() {
        verifier.consume_recovery_code(&mut account, rc).is_ok()
    } else {
        false
    };
    if !verified {
        return Err(WebError::Unauthorized("invalid mfa code".into()));
    }
    totp.confirm(&ticket.user_id, account)
        .await
        .map_err(WebError::Internal)?;

    let user = users
        .find_by_id(&ticket.user_id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::Unauthorized("user missing".into()))?;
    let now = unix_now();
    let tenant = binding_from_pending(&ticket);
    super::auth::ensure_control_shell_available(&tenant)?;
    let _ = products;
    let tenant_permissions = match (&tenant, user.is_super_admin) {
        (_, true) => user.permissions.clone(),
        (forge_auth::TenantBinding::Tenant { tenant_id }, false) => catalog
            .get_membership(user.id.clone(), tenant_id.clone())
            .await
            .map_err(WebError::Internal)?
            .filter(|membership| membership.status == crate::catalog::MembershipStatus::Active)
            .map(|membership| membership.permissions)
            .unwrap_or_else(|| user.permissions.clone()),
        _ => user.permissions.clone(),
    };
    // MFA completion lands control / tenant_base; product entry is a later switch.
    let session = SessionRecord::build(
        new_session_id(),
        user.id.clone(),
        tenant_permissions.clone(),
        user.perm_version,
        Some("admin".into()),
        now,
        expiry_from_ttl(Some(DEFAULT_SESSION_TTL), now),
        tenant,
        None,
    )
    .map_err(WebError::BadRequest)?
    .with_mfa_verified(true);
    sessions
        .create(session.clone())
        .await
        .map_err(WebError::from)?;
    session_response(
        &session,
        &user,
        cookie.0,
        return_session_token(&headers),
    )
}

pub(super) async fn issue_pending_for_login(
    pending: &SharedMfaPending,
    user_id: String,
    client_ip: Option<String>,
    factors: Vec<String>,
    binding: &forge_auth::TenantBinding,
) -> Result<crate::enterprise_auth::MfaPendingTicket, String> {
    let (binding_kind, tenant_id) = match binding {
        forge_auth::TenantBinding::Global => (Some("global".into()), None),
        forge_auth::TenantBinding::Tenant { tenant_id } => {
            (Some("tenant".into()), Some(tenant_id.clone()))
        }
    };
    let ticket = crate::enterprise_auth::MfaPendingTicket {
        token: Uuid::new_v4().to_string(),
        user_id,
        client_ip,
        factors,
        expires_at_unix: unix_now() + MFA_PENDING_TTL_SECS,
        binding_kind,
        tenant_id,
    };
    pending.save(ticket.clone()).await?;
    Ok(ticket)
}

fn binding_from_pending(
    ticket: &crate::enterprise_auth::MfaPendingTicket,
) -> forge_auth::TenantBinding {
    match ticket.binding_kind.as_deref() {
        Some("global") => forge_auth::TenantBinding::Global,
        Some("tenant") => ticket
            .tenant_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(forge_auth::TenantBinding::tenant)
            .unwrap_or_else(forge_auth::TenantBinding::single_default),
        _ => forge_auth::TenantBinding::single_default(),
    }
}

fn session_response(
    session: &SessionRecord,
    user: &forge_auth::UserAccount,
    secure: bool,
    include_token: bool,
) -> Result<Response, WebError> {
    let max_age = session
        .expires_at_unix
        .map(|exp| exp.saturating_sub(forge_auth::unix_now()))
        .unwrap_or(60 * 60 * 12);
    let mut body = json!({
        "expires_at": session.expires_at_unix,
        "tenant_binding": match &session.tenant {
            forge_auth::TenantBinding::Global => json!({ "kind": "global" }),
            forge_auth::TenantBinding::Tenant { tenant_id } => json!({
                "kind": "tenant",
                "tenant_id": tenant_id,
            }),
        },
        "products": [],
        "product_selection_required": false,
    });
    if let Some(obj) = body.as_object_mut() {
        if let Some(shell) = super::auth::session_shell_fields(
            session,
            super::auth::must_change_password(user),
        )
        .as_object()
        {
            for (key, value) in shell {
                obj.insert(key.clone(), value.clone());
            }
        }
    }
    if include_token {
        body["token"] = json!(session.session_id);
    }
    json_response_with_cookie(
        StatusCode::OK,
        &body,
        set_session_cookie(&session.session_id, max_age, secure),
    )
}

#[derive(Deserialize)]
pub(super) struct WebAuthnRegFinishIn {
    challenge_id: String,
    challenge_b64: String,
    credential_id: String,
    public_key_b64: String,
    sign_count: u32,
    client_data_json_b64: String,
    authenticator_data_b64: String,
    signature_b64: String,
    client_origin: String,
}

fn b64(s: &str) -> Result<Vec<u8>, WebError> {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s)
        .or_else(|_| base64::engine::general_purpose::STANDARD.decode(s))
        .map_err(|e| WebError::BadRequest(e.to_string()))
}

pub(super) async fn webauthn_register_begin(
    user: CurrentUser,
    State(wa): State<SharedWebAuthn>,
) -> Result<Json<Value>, WebError> {
    let reg = wa
        .begin_registration(&user.user.id)
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    Ok(Json(json!({
        "challenge_id": reg.challenge_id,
        "challenge_b64": base64::Engine::encode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            &reg.challenge
        ),
        "rp_id": reg.rp_id,
        "origin": reg.origin,
        "user_id": reg.user_id,
    })))
}

pub(super) async fn webauthn_register_finish(
    user: CurrentUser,
    State(wa): State<SharedWebAuthn>,
    State(store): State<SharedWebAuthnCreds>,
    Json(input): Json<WebAuthnRegFinishIn>,
) -> Result<Json<Value>, WebError> {
    let challenge = b64(&input.challenge_b64)?;
    let client_data = b64(&input.client_data_json_b64)?;
    let auth_data = b64(&input.authenticator_data_b64)?;
    let signature = b64(&input.signature_b64)?;
    let registration = WebAuthnRegistration {
        challenge_id: input.challenge_id,
        challenge,
        rp_id: wa.rp_id().to_string(),
        origin: wa.origin().to_string(),
        user_id: user.user.id.clone(),
        created_at_unix: unix_now(),
    };
    let finish = RegistrationFinish {
        client_origin: &input.client_origin,
        credential_id: input.credential_id,
        public_key: b64(&input.public_key_b64)?,
        sign_count: input.sign_count,
        client_data_json: &client_data,
        authenticator_data: &auth_data,
        signature: &signature,
    };
    let cred = wa
        .finish_registration(&registration, finish)
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    store.save(cred.clone()).await.map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true, "id": cred.id })))
}

pub(super) async fn webauthn_revoke(
    user: CurrentUser,
    State(store): State<SharedWebAuthnCreds>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    store
        .revoke(&id, &user.user.id)
        .await
        .map_err(WebError::BadRequest)?;
    Ok(Json(json!({ "ok": true })))
}

/// Loopback-only soft enroll (Forge uses a compact WebAuthn profile; browser
/// attestation mapping is not the product ceremony yet).
pub(super) async fn webauthn_register_soft(
    user: CurrentUser,
    State(wa): State<SharedWebAuthn>,
    State(store): State<SharedWebAuthnCreds>,
) -> Result<Json<Value>, WebError> {
    if !is_loopback_bind() {
        return Err(WebError::Forbidden(
            "soft WebAuthn enroll is loopback-only; use register/begin+finish for live ceremonies"
                .into(),
        ));
    }
    let registration = wa
        .begin_registration(&user.user.id)
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    let mut authenticator = WebAuthnTestAuthenticator::new();
    let cred = authenticator
        .finish_registration(&wa, &registration, wa.origin())
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    store.save(cred.clone()).await.map_err(WebError::Internal)?;
    Ok(Json(json!({
        "ok": true,
        "id": cred.id,
        "soft": true,
        "origin": cred.origin,
    })))
}

#[derive(Deserialize)]
pub(super) struct WebAuthnAssertBeginIn {
    pending_token: String,
}

#[derive(Deserialize)]
pub(super) struct WebAuthnAssertFinishIn {
    pending_token: String,
    challenge_id: String,
    challenge_b64: String,
    credential_id: String,
    sign_count: u32,
    client_data_json_b64: String,
    authenticator_data_b64: String,
    signature_b64: String,
    client_origin: String,
}

async fn peek_webauthn_pending(
    pending: &SharedMfaPending,
    token: &str,
    client_ip: Option<&str>,
) -> Result<crate::enterprise_auth::MfaPendingTicket, WebError> {
    let ticket = pending
        .peek(token, unix_now(), client_ip)
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::Unauthorized("mfa pending expired".into()))?;
    if !ticket.factors.iter().any(|f| f == "webauthn") {
        return Err(WebError::BadRequest("webauthn not in factors".into()));
    }
    Ok(ticket)
}

async fn load_active_webauthn_creds(
    wa: &SharedWebAuthn,
    creds: &SharedWebAuthnCreds,
    user_id: &str,
) -> Result<Vec<forge_auth::WebAuthnCredential>, WebError> {
    let stored = creds
        .list_for_user(user_id)
        .await
        .map_err(WebError::Internal)?;
    let active: Vec<_> = stored.into_iter().filter(|c| !c.revoked).collect();
    if active.is_empty() {
        return Err(WebError::Unauthorized("no webauthn credentials".into()));
    }
    for cred in &active {
        wa.upsert_credential(cred.clone());
    }
    Ok(active)
}

/// Begin WebAuthn assertion during MFA login (public; peeks pending ticket).
pub(super) async fn webauthn_assert_begin(
    State(wa): State<SharedWebAuthn>,
    State(creds): State<SharedWebAuthnCreds>,
    State(pending): State<SharedMfaPending>,
    State(trust): State<TrustForwarded>,
    PeerAddr(peer): PeerAddr,
    headers: http::HeaderMap,
    Json(input): Json<WebAuthnAssertBeginIn>,
) -> Result<Json<Value>, WebError> {
    let client_ip = super::client_ip(&headers, peer, trust.0);
    let ticket =
        peek_webauthn_pending(&pending, &input.pending_token, client_ip.as_deref()).await?;
    let _ = load_active_webauthn_creds(&wa, &creds, &ticket.user_id).await?;

    let assertion = wa
        .begin_assertion(&ticket.user_id)
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    Ok(Json(json!({
        "challenge_id": assertion.challenge_id,
        "challenge_b64": base64::Engine::encode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            &assertion.challenge
        ),
        "rp_id": assertion.rp_id,
        "origin": assertion.origin,
        "user_id": assertion.user_id,
        "allow_credential_ids": assertion.allow_credential_ids,
    })))
}

/// Finish WebAuthn assertion during MFA login (public; consumes pending on success).
pub(super) async fn webauthn_assert_finish(
    State(wa): State<SharedWebAuthn>,
    State(creds): State<SharedWebAuthnCreds>,
    State(pending): State<SharedMfaPending>,
    State(users): State<SharedUsers>,
    State(sessions): State<SharedSessions>,
    State(catalog): State<SharedCatalog>,
    State(products): State<crate::SharedProductRegistry>,
    State(cookie): State<SecureSessionCookie>,
    State(trust): State<TrustForwarded>,
    PeerAddr(peer): PeerAddr,
    headers: http::HeaderMap,
    Json(input): Json<WebAuthnAssertFinishIn>,
) -> Result<Response, WebError> {
    let client_ip = super::client_ip(&headers, peer, trust.0);
    let ticket =
        peek_webauthn_pending(&pending, &input.pending_token, client_ip.as_deref()).await?;
    let active = load_active_webauthn_creds(&wa, &creds, &ticket.user_id).await?;
    let allow_credential_ids: Vec<String> = active.iter().map(|c| c.id.clone()).collect();

    let challenge = b64(&input.challenge_b64)?;
    let client_data = b64(&input.client_data_json_b64)?;
    let auth_data = b64(&input.authenticator_data_b64)?;
    let signature = b64(&input.signature_b64)?;
    let assertion = WebAuthnAssertionRequest {
        challenge_id: input.challenge_id.clone(),
        challenge,
        rp_id: wa.rp_id().to_string(),
        origin: wa.origin().to_string(),
        user_id: ticket.user_id.clone(),
        allow_credential_ids,
        created_at_unix: unix_now(),
    };
    let updated = wa
        .finish_assertion(
            &assertion,
            AssertionFinish {
                client_origin: &input.client_origin,
                credential_id: &input.credential_id,
                sign_count: input.sign_count,
                client_data_json: &client_data,
                authenticator_data: &auth_data,
                signature: &signature,
            },
        )
        .map_err(|e| WebError::Unauthorized(e.to_string()))?;
    creds
        .update_sign_count(&updated.id, updated.sign_count)
        .await
        .map_err(WebError::Internal)?;

    let _ = pending
        .consume(&input.pending_token, unix_now(), client_ip.as_deref())
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::Unauthorized("mfa pending expired".into()))?;

    let user = users
        .find_by_id(&ticket.user_id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::Unauthorized("user missing".into()))?;
    let now = unix_now();
    let tenant = binding_from_pending(&ticket);
    super::auth::ensure_control_shell_available(&tenant)?;
    let _ = products;
    let tenant_permissions = match (&tenant, user.is_super_admin) {
        (_, true) => user.permissions.clone(),
        (forge_auth::TenantBinding::Tenant { tenant_id }, false) => catalog
            .get_membership(user.id.clone(), tenant_id.clone())
            .await
            .map_err(WebError::Internal)?
            .filter(|membership| membership.status == crate::catalog::MembershipStatus::Active)
            .map(|membership| membership.permissions)
            .unwrap_or_else(|| user.permissions.clone()),
        _ => user.permissions.clone(),
    };
    let session = SessionRecord::build(
        new_session_id(),
        user.id.clone(),
        tenant_permissions.clone(),
        user.perm_version,
        Some("admin".into()),
        now,
        expiry_from_ttl(Some(DEFAULT_SESSION_TTL), now),
        tenant,
        None,
    )
    .map_err(WebError::BadRequest)?
    .with_mfa_verified(true);
    sessions
        .create(session.clone())
        .await
        .map_err(WebError::from)?;
    session_response(
        &session,
        &user,
        cookie.0,
        return_session_token(&headers),
    )
}

#[cfg(test)]
mod webauthn_assert_tests {
    use super::*;
    use crate::enterprise_auth::{
        MemoryMfaPendingStore, MemoryWebAuthnCredStore, MfaPendingStore, WebAuthnCredStore,
    };
    use crate::catalog::{
        active_membership, MembershipStore, RoleRecord, RoleScope, RoleStore, TenantRecord,
        TenantStatus, TenantStore,
    };
    use axum::body::to_bytes;
    use axum::extract::State;
    use axum::response::Response;
    use axum::Json;
    use forge_auth::{
        plaintext_hasher, MemorySessionStore, MemoryUserDirectory, UserAccount, UserStatus,
        WebAuthnAssertionRequest,
    };
    use forge_kernel::core::{AttrMap, EntryId, Identity};
    use forge_kernel::install_bind_context;
    use std::sync::OnceLock;
    use tokio::sync::Mutex;

    fn bind_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    async fn body_json(resp: Response) -> Value {
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.expect("body");
        serde_json::from_slice(&bytes).expect("json body")
    }

    fn encode(bytes: &[u8]) -> String {
        base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, bytes)
    }

    #[tokio::test]
    async fn webauthn_soft_enroll_forbidden_off_loopback() {
        let _guard = bind_lock().lock().await;
        install_bind_context(false);
        let wa: SharedWebAuthn =
            Arc::new(WebAuthnService::new("localhost", "http://localhost:5180"));
        let store: SharedWebAuthnCreds = Arc::new(MemoryWebAuthnCredStore::new());
        let user = CurrentUser {
            user: UserAccount {
                id: "u1".into(),
                username: "ada".into(),
                password: "x".into(),
                status: UserStatus::Active,
                permissions: vec![],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),

                is_super_admin: false,
            },
            session_id: "s1".into(),
            identity: Identity {
                user_id: Some("u1".into()),
                entry: Some(EntryId::new("admin")),
                attrs: AttrMap::new(),
                perm_version: 1,
            },

            tenant: forge_auth::TenantBinding::single_default(),
            product_id: None,
            effective_permissions: None,
        };
        let err = match webauthn_register_soft(user, State(wa), State(store)).await {
            Ok(_) => panic!("must forbid"),
            Err(e) => e,
        };
        assert!(matches!(err, WebError::Forbidden(_)));
        install_bind_context(true);
    }

    #[tokio::test]
    async fn webauthn_assert_finish_issues_session_and_bumps_sign_count() {
        let _guard = bind_lock().lock().await;
        install_bind_context(true);
        let origin = "http://localhost:5180";
        let wa: SharedWebAuthn = Arc::new(WebAuthnService::new("localhost", origin));
        let store: SharedWebAuthnCreds = Arc::new(MemoryWebAuthnCredStore::new());
        let pending: SharedMfaPending = Arc::new(MemoryMfaPendingStore::new());
        let users_dir = Arc::new(MemoryUserDirectory::new());
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        let hasher = plaintext_hasher();
        let user_id = "user-assert";
        users_dir
            .upsert(UserAccount {
                id: user_id.into(),
                username: "ada".into(),
                password: hasher.hash("secret").expect("hash"),
                status: UserStatus::Active,
                permissions: vec!["*".into()],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),

                is_super_admin: false,
            })
            .await
            .expect("user");
        let users: SharedUsers = users_dir;

        // The login binds a product: the account holds the tenant role of one
        // assigned product (an empty catalog no longer falls back).
        let memory = crate::catalog::MemoryCatalog::new();
        memory
            .save_role(RoleRecord {
                id: "default-platform".into(),
                scope: RoleScope::Tenant,
                tenant_id: Some("default".into()),
                name: "default-platform".into(),
                ..Default::default()
            })
            .await
            .expect("role");
        memory
            .save_membership(active_membership(
                user_id,
                "default",
                vec!["default-platform".into()],
                None,
            ))
            .await
            .expect("membership");
        memory
            .update_tenant_with_products(
                TenantRecord {
                    id: "default".into(),
                    name: "Default".into(),
                    status: TenantStatus::Active,
                    description: None,
                    created_at: 0,
                    updated_at: 0,
                },
                vec!["commerce.suite".into()],
            )
            .await
            .expect("tenant products");

        let catalog_store: crate::routes::SharedCatalog = Arc::new(memory);
        let app_catalog: crate::app_catalog::SharedAppCatalog = Arc::new(
            crate::app_catalog::AppCatalog::build(
                &[
                    forge_kernel::module::ModuleDescriptor::new(crate::MODULE_ID)
                        .module_kind(forge_kernel::module::ModuleKind::Platform),
                ],
                &[(
                    crate::MODULE_ID.into(),
                    crate::platform_application_surface(),
                )],
            )
            .expect("app catalog"),
        );

        let mut authenticator = WebAuthnTestAuthenticator::new();
        let reg = wa.begin_registration(user_id).expect("begin reg");
        let cred = authenticator
            .finish_registration(&wa, &reg, origin)
            .expect("finish reg");
        WebAuthnCredStore::save(store.as_ref(), cred.clone())
            .await
            .expect("save cred");

        let ticket = issue_pending_for_login(
            &pending,
            user_id.into(),
            None,
            vec!["webauthn".into()],
            &forge_auth::TenantBinding::single_default(),
        )
        .await
        .expect("pending");

        let begin = webauthn_assert_begin(
            State(wa.clone()),
            State(store.clone()),
            State(pending.clone()),
            State(TrustForwarded(false)),
            PeerAddr(None),
            http::HeaderMap::new(),
            Json(WebAuthnAssertBeginIn {
                pending_token: ticket.token.clone(),
            }),
        )
        .await
        .expect("assert begin");
        let begin_body = begin.0;
        let challenge_id = begin_body["challenge_id"].as_str().unwrap().to_string();
        let challenge_b64 = begin_body["challenge_b64"].as_str().unwrap().to_string();
        let challenge = base64::Engine::decode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            &challenge_b64,
        )
        .expect("challenge");
        let allow: Vec<String> = begin_body["allow_credential_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();

        let assertion = WebAuthnAssertionRequest {
            challenge_id: challenge_id.clone(),
            challenge,
            rp_id: "localhost".into(),
            origin: origin.into(),
            user_id: user_id.into(),
            allow_credential_ids: allow,
            created_at_unix: unix_now(),
        };
        let next_count = cred.sign_count.saturating_add(1);
        let (client_data, auth_data, signature) =
            authenticator.client_assertion_parts(&assertion, next_count);

        let mut headers = http::HeaderMap::new();
        headers.insert(
            "x-forge-return-token",
            http::HeaderValue::from_static("true"),
        );
        let resp = webauthn_assert_finish(
            State(wa),
            State(store.clone()),
            State(pending.clone()),
            State(users),
            State(sessions),
            State(catalog_store),
            State(Arc::new(
                crate::product_catalog::ProductRegistry::from_catalog(
                    crate::product_catalog::ProductCatalog::build(
                        vec![crate::product_catalog::Product {
                            id: "commerce.suite".into(),
                            title: "Platform".into(),
                            apps: vec![crate::PLATFORM_APP_KEY.into()],
                            ..Default::default()
                        }],
                        app_catalog.as_ref(),
                    )
                    .expect("products"),
                ),
            )),
            State(SecureSessionCookie(false)),
            State(TrustForwarded(false)),
            PeerAddr(None),
            headers,
            Json(WebAuthnAssertFinishIn {
                pending_token: ticket.token.clone(),
                challenge_id,
                challenge_b64,
                credential_id: cred.id.clone(),
                sign_count: next_count,
                client_data_json_b64: encode(&client_data),
                authenticator_data_b64: encode(&auth_data),
                signature_b64: encode(&signature),
                client_origin: origin.into(),
            }),
        )
        .await
        .expect("assert finish");

        assert!(resp.headers().contains_key(http::header::SET_COOKIE));
        let body = body_json(resp).await;
        assert!(body["token"].as_str().is_some());
        assert_eq!(body["scope"], "tenant_base");
        assert_eq!(body["identity_domain"], "tenant");
        assert!(body["product_id"].is_null());
        assert_eq!(body["product_selection_required"], false);
        assert_eq!(body["must_change_password"], false);

        let updated = WebAuthnCredStore::get(store.as_ref(), &cred.id)
            .await
            .expect("get")
            .expect("cred");
        assert_eq!(updated.sign_count, next_count);
        assert!(
            MfaPendingStore::peek(pending.as_ref(), &ticket.token, unix_now(), None)
                .await
                .unwrap()
                .is_none()
        );
    }
}
