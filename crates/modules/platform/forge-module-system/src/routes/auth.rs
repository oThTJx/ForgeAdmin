//! Auth routes: login, me, logout, change password, locale, session tenant bind.

use super::{apps, PeerAddr};
use super::{
    mfa, public_user, return_session_token, SecureSessionCookie, SharedCaptchas, SharedCatalog,
    SharedHasher, SharedSessions, SharedUsers, TrustForwarded,
};
use crate::app_catalog::{SharedAppAccessPolicy, SharedAppCatalog};
use crate::captcha::{CaptchaChallenge, CAPTCHA_TTL_SECS, PASS_MARK};
use crate::catalog::{LoginLogRecord, TenantStatus, UserTenantMembership};
use crate::enterprise_auth::SharedTotpStore;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use forge_auth::{
    clear_session_cookie, new_session_id, set_session_cookie, unix_now, CurrentUser, SessionRecord,
    SharedAuth, TenantBinding,
};
use forge_module_system_api::SharedLoginMfa;
use forge_web_axum::{record_domain_failure, OriginPolicy, WebError, DOMAIN_LOGIN};
use http::header::{HeaderMap, HOST, ORIGIN, REFERER};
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
    /// Optional explicit tenant for platform operators or multi-membership pick.
    #[serde(default)]
    tenant_id: Option<String>,
    /// Platform operators may request Global (`FORGE_TENANT_MODE=multi`).
    #[serde(default)]
    global: bool,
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

/// Resolve the session tenant binding at login (ADR-031 / MT1 Task 4).
async fn resolve_login_tenant_binding(
    catalog: &dyn crate::catalog::CatalogStore,
    tenant_scope: &crate::tenant::TenantScope,
    account: &forge_auth::UserAccount,
    requested_tenant: Option<&str>,
    request_global: bool,
) -> Result<Result<TenantBinding, Value>, WebError> {
    use crate::catalog::TenantStatus;

    if !tenant_scope.is_multi() {
        return Ok(Ok(TenantBinding::single_default()));
    }

    // Domain rule: holding no tenant membership at all makes the account a
    // deployment (platform) principal. Platform domain sessions never carry a
    // tenant; tenant-scoped reads use the list filters instead.
    let any_membership = catalog
        .list_memberships_for_user(account.id.clone())
        .await
        .map_err(WebError::Internal)?;
    if any_membership.is_empty() {
        return Ok(Ok(TenantBinding::Global));
    }
    let _ = (requested_tenant, request_global);

    let memberships = catalog
        .list_active_memberships_for_user(account.id.clone())
        .await
        .map_err(WebError::Internal)?;
    // Only tenant-domain rows bind a session: a deployment membership has no
    // tenant to bind to (platform users land on `Global`).
    let mut active: Vec<(String, UserTenantMembership, String)> = Vec::new();
    for membership in memberships {
        let Some(tenant_id) = membership.tenant_id.clone() else {
            continue;
        };
        let Some(tenant) = catalog
            .get_tenant(tenant_id.clone())
            .await
            .map_err(WebError::Internal)?
        else {
            continue;
        };
        if tenant.status != TenantStatus::Active {
            continue;
        }
        active.push((tenant_id, membership, tenant.name));
    }

    if let Some(requested) = requested_tenant.map(str::trim).filter(|s| !s.is_empty()) {
        let allowed = active.iter().any(|(tenant, _, _)| tenant == requested);
        if !allowed {
            return Err(WebError::Forbidden("tenant_forbidden".into()));
        }
        return Ok(Ok(TenantBinding::tenant(requested)));
    }

    match active.len() {
        0 => Err(WebError::Forbidden("tenant_required".into())),
        1 => Ok(Ok(TenantBinding::tenant(active[0].0.clone()))),
        _ => Ok(Err(json!({
            "tenant_selection_required": true,
            "tenants": active.iter().map(|(tenant, _, name)| json!({
                "id": tenant,
                "name": name,
            })).collect::<Vec<_>>(),
        }))),
    }
}

pub(super) async fn login(
    State(auth): State<SharedAuth>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(sessions): State<SharedSessions>,
    State(captchas): State<SharedCaptchas>,
    State(mfa): State<SharedLoginMfa>,
    State(tenant_scope): State<crate::tenant::SharedTenantScope>,
    State(app_catalog): State<SharedAppCatalog>,
    State(app_policy): State<SharedAppAccessPolicy>,
    State(products): State<crate::SharedProductRegistry>,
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
            let binding = match resolve_login_tenant_binding(
                catalog.as_ref(),
                tenant_scope.as_ref(),
                &account,
                input.tenant_id.as_deref(),
                input.global,
            )
            .await?
            {
                Ok(binding) => binding,
                Err(selection) => {
                    // Multi-membership picker: drop the premature session.
                    let _ = sessions.delete(&session.session_id).await;
                    let _ = catalog
                        .append_login_log(LoginLogRecord {
                            id: Uuid::new_v4().to_string(),
                            username: input.username,
                            user_id: Some(session.user_id),
                            success: false,
                            message: "tenant_selection_required".into(),
                            at_unix: unix_now(),
                            entry: input.entry,
                        })
                        .await;
                    return json_response(StatusCode::OK, &selection);
                }
            };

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
                // Password ok but MFA required — drop the premature session;
                // binding rides on the pending ticket until challenge completes.
                let _ = mfa.sessions.delete(&session.session_id).await;
                let ticket = mfa::issue_pending_for_login(
                    &mfa.pending,
                    session.user_id.clone(),
                    client_ip,
                    factors.clone(),
                    &binding,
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

            // Resolve the session's application (ADR-030 §6.2): zero grants fail
            // login, a single grant binds directly, several go to the picker.
            // Transitional: the app gate and the app/product agreement are owned
            // by Tasks 20–21 — until they land, a role-only user is still stopped
            // here with `no_app_granted`, and `app_key` may sit outside the bound
            // product's apps. The product binding below is the v7 authority.
            products
                .ensure_fresh(std::time::Duration::from_secs(5))
                .await
                .map_err(WebError::Internal)?;
            let product_catalog = products.snapshot();
            let app_binding = match apps::resolve_login_app_binding(
                catalog.as_ref(),
                app_catalog.as_ref(),
                product_catalog.as_ref(),
                app_policy.as_ref(),
                tenant_scope.as_ref(),
                &account,
                &binding,
            )
            .await
            {
                Ok(binding) => binding,
                Err(error) => {
                    let _ = sessions.delete(&session.session_id).await;
                    record_domain_failure(DOMAIN_LOGIN);
                    let _ = catalog
                        .append_login_log(LoginLogRecord {
                            id: Uuid::new_v4().to_string(),
                            username: input.username,
                            user_id: Some(session.user_id),
                            success: false,
                            message: error.to_string(),
                            at_unix: unix_now(),
                            entry: input.entry,
                        })
                        .await;
                    return Err(error);
                }
            };

            // Product scope (design 2026-12-16): one product binds directly,
            // several send the client to the product picker.
            let product_binding = match apps::resolve_login_product_binding(
                catalog.as_ref(),
                product_catalog.as_ref(),
                &account,
                &binding,
            )
            .await
            {
                Ok(binding) => binding,
                Err(error) => {
                    let _ = sessions.delete(&session.session_id).await;
                    record_domain_failure(DOMAIN_LOGIN);
                    let _ = catalog
                        .append_login_log(LoginLogRecord {
                            id: Uuid::new_v4().to_string(),
                            username: input.username,
                            user_id: Some(session.user_id),
                            success: false,
                            message: error.to_string(),
                            at_unix: unix_now(),
                            entry: input.entry,
                        })
                        .await;
                    return Err(error);
                }
            };

            // Stamp the binding on the just-created session (login defaults to single).
            let mut bound = session.clone();
            bound.tenant = binding.clone();
            bound.app_key = app_binding.app_key.clone();
            bound.product_id = product_binding.product_id.clone();
            // Tenant authority = the bound membership. Super admin (root) and
            // legacy single-mode users without a membership keep account codes.
            bound.permissions = match (&binding, account.is_super_admin) {
                (_, true) => account.permissions.clone(),
                (TenantBinding::Tenant { tenant_id }, false) => catalog
                    .get_membership(account.id.clone(), tenant_id.clone())
                    .await
                    .map_err(WebError::Internal)?
                    .filter(|membership| {
                        membership.status == crate::catalog::MembershipStatus::Active
                    })
                    .map(|membership| membership.permissions)
                    .unwrap_or_else(|| account.permissions.clone()),
                (TenantBinding::Global, false) => account.permissions.clone(),
            };
            sessions
                .create(bound.clone())
                .await
                .map_err(WebError::from)?;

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
            let max_age = bound
                .expires_at_unix
                .map(|exp| exp.saturating_sub(unix_now()))
                .unwrap_or(60 * 60 * 12);
            let mut body = json!({
                "expires_at": bound.expires_at_unix,
                "tenant_binding": session_binding_json(&binding),
                "app_key": bound.app_key.clone(),
                "applications": app_binding.applications,
                "app_selection_required": app_binding.selection_required,
                "product_id": bound.product_id,
                "products": product_binding.products,
                "product_selection_required": product_binding.selection_required,
            });
            if return_session_token(&headers) {
                body["token"] = json!(bound.session_id);
            }
            json_response_with_cookie(
                StatusCode::OK,
                &body,
                set_session_cookie(&bound.session_id, max_age, cookie.0),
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

fn session_binding_json(binding: &TenantBinding) -> Value {
    match binding {
        TenantBinding::Tenant { tenant_id } => json!({
            "kind": "tenant",
            "tenant_id": tenant_id,
        }),
        TenantBinding::Global => json!({ "kind": "global" }),
    }
}

fn actor_is_super_admin(user: &CurrentUser) -> bool {
    crate::tenant::is_super_admin_actor(user)
}

/// Same-origin guard for session-mutating POSTs (ADR-031).
///
/// Prefers `Origin`; when absent (some non-browser clients), derives an origin
/// from `Referer`. Missing both fails closed.
pub(super) fn require_same_origin(headers: &HeaderMap) -> Result<(), WebError> {
    if headers.get(ORIGIN).is_some() {
        return OriginPolicy::same_origin().check(headers.get(ORIGIN), headers.get(HOST));
    }
    let referer = headers
        .get(REFERER)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| WebError::Forbidden("missing Origin".into()))?;
    let uri: http::Uri = referer
        .parse()
        .map_err(|_| WebError::Forbidden("invalid Referer".into()))?;
    let scheme = uri
        .scheme_str()
        .ok_or_else(|| WebError::Forbidden("invalid Referer".into()))?;
    let authority = uri
        .authority()
        .ok_or_else(|| WebError::Forbidden("invalid Referer".into()))?;
    let derived = format!("{scheme}://{authority}");
    let value = http::HeaderValue::from_str(&derived)
        .map_err(|_| WebError::Forbidden("invalid Referer".into()))?;
    OriginPolicy::same_origin().check(Some(&value), headers.get(HOST))
}

pub(super) async fn me(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(products): State<crate::SharedProductRegistry>,
    State(tenant_scope): State<crate::tenant::SharedTenantScope>,
) -> Result<Json<Value>, WebError> {
    // Assignment view comes from the session's bound membership (ADR-031):
    // there is no user-row role list any more.
    let membership = match &user.tenant {
        TenantBinding::Tenant { tenant_id } => catalog
            .get_membership(user.user.id.clone(), tenant_id.clone())
            .await
            .map_err(WebError::Internal)?,
        TenantBinding::Global => None,
    };
    let mut body = public_user(&user.user, membership.as_ref());
    let tenant_name = match &user.tenant {
        TenantBinding::Tenant { tenant_id } => catalog
            .get_tenant(tenant_id.clone())
            .await
            .map_err(WebError::Internal)?
            .map(|t| t.name),
        TenantBinding::Global => None,
    };
    if let Some(obj) = body.as_object_mut() {
        obj.insert("tenant_mode".into(), json!(tenant_scope.as_str()));
        obj.insert("is_super_admin".into(), json!(actor_is_super_admin(&user)));
        obj.insert("tenant_binding".into(), session_binding_json(&user.tenant));
        obj.insert("tenant_name".into(), json!(tenant_name));
        obj.insert("app_key".into(), json!(user.app_key));
        obj.insert(
            "domain".into(),
            json!(match user.tenant {
                TenantBinding::Global => "platform",
                TenantBinding::Tenant { .. } => "tenant",
            }),
        );
        let _ = products
            .ensure_fresh(std::time::Duration::from_secs(5))
            .await;
        let product_catalog = products.snapshot();
        let product_binding = match &user.tenant {
            TenantBinding::Global => TenantBinding::Global,
            TenantBinding::Tenant { tenant_id } => TenantBinding::tenant(tenant_id.as_str()),
        };
        let product_cards = apps::resolve_login_product_binding(
            catalog.as_ref(),
            product_catalog.as_ref(),
            &user.user,
            &product_binding,
        )
        .await
        .map(|binding| binding.products)
        .unwrap_or_default();
        obj.insert("product_id".into(), json!(user.product_id));
        obj.insert("products".into(), json!(product_cards));
        obj.insert(
            "product_selection_required".into(),
            json!(user.product_id.is_none() && !product_cards.is_empty()),
        );
        let memberships = if matches!(user.tenant, TenantBinding::Global) {
            Vec::new()
        } else {
            let rows = catalog
                .list_active_memberships_for_user(user.user.id.clone())
                .await
                .map_err(WebError::Internal)?;
            let mut out = Vec::new();
            for m in rows {
                // Session-switchable memberships are tenant-domain rows only.
                let Some(tenant_id) = m.tenant_id.clone() else {
                    continue;
                };
                let name = catalog
                    .get_tenant(tenant_id)
                    .await
                    .map_err(WebError::Internal)?
                    .map(|t| t.name);
                out.push(json!({
                    "tenant_id": m.tenant_id,
                    "name": name,
                    "role_ids": m.role_ids,
                    "dept_id": m.dept_id,
                }));
            }
            out
        };
        obj.insert("memberships".into(), json!(memberships));
    }
    Ok(Json(body))
}

#[derive(Deserialize)]
pub(super) struct BindSessionTenantIn {
    /// Concrete tenant id, or omit/`null` with `global: true` for platform All.
    tenant_id: Option<String>,
    #[serde(default)]
    global: bool,
}

/// Rebind the current session to a tenant or Global (ADR-031).
///
/// Rotates the session id, validates Origin/Referer, clears `app_key`, and
/// reloads membership permissions when a membership store is available (Task 5).
pub(super) async fn bind_session_tenant(
    user: CurrentUser,
    headers: HeaderMap,
    State(sessions): State<SharedSessions>,
    State(catalog): State<SharedCatalog>,
    State(tenant_scope): State<crate::tenant::SharedTenantScope>,
    State(cookie): State<SecureSessionCookie>,
    Json(input): Json<BindSessionTenantIn>,
) -> Result<Response, WebError> {
    require_same_origin(&headers)?;
    if !tenant_scope.is_multi() {
        return Err(WebError::BadRequest(
            "tenant switch requires FORGE_TENANT_MODE=multi".into(),
        ));
    }

    // Tenant switching is a tenant-domain behaviour: the platform domain never
    // enters a tenant (read filters live inside the pages instead).
    if matches!(user.tenant, TenantBinding::Global) || input.global {
        return Err(WebError::Forbidden("platform_domain_required".into()));
    }
    let tenant_id = input
        .tenant_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| WebError::BadRequest("tenant_id required".into()))?
        .to_string();
    let record = catalog
        .get_tenant(tenant_id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::NotFound)?;
    if record.status != TenantStatus::Active {
        return Err(WebError::Forbidden("tenant_disabled".into()));
    }
    let membership = catalog
        .get_membership(user.user.id.clone(), tenant_id.clone())
        .await
        .map_err(WebError::Internal)?;
    let allowed = membership
        .as_ref()
        .is_some_and(|m| m.status == crate::catalog::MembershipStatus::Active);
    if !allowed {
        return Err(WebError::Forbidden("tenant_forbidden".into()));
    }
    let next_binding = TenantBinding::tenant(tenant_id);

    let current = sessions
        .get(&user.session_id)
        .await
        .map_err(WebError::from)?
        .ok_or_else(|| WebError::Unauthorized("session missing".into()))?;

    let now = unix_now();
    let new_id = new_session_id();
    let expires_at_unix = current.expires_at_unix;
    // The product scope is tenant-specific: clear it so the client re-picks a
    // product in the new tenant (single product binds on the next entry).
    let next_app_key: Option<String> = None;
    // Re-resolve tenant authority from the target membership, never from the
    // account-level union of every tenant.
    let membership_permissions = membership
        .as_ref()
        .map(|row| row.permissions.clone())
        .unwrap_or_else(|| user.user.permissions.clone());
    let rotated = SessionRecord {
        session_id: new_id.clone(),
        user_id: current.user_id,
        permissions: membership_permissions,
        perm_version: user.user.perm_version,
        entry_id: current.entry_id,
        created_at_unix: now,
        expires_at_unix,
        tenant: next_binding.clone(),
        app_key: next_app_key.clone(),
    product_id: None,
    };
    sessions.create(rotated).await.map_err(WebError::from)?;
    sessions
        .delete(&user.session_id)
        .await
        .map_err(WebError::from)?;

    let max_age = expires_at_unix
        .map(|exp| exp.saturating_sub(now))
        .unwrap_or(60 * 60 * 12);
    let tenant_name = match &next_binding {
        TenantBinding::Tenant { tenant_id } => catalog
            .get_tenant(tenant_id.clone())
            .await
            .map_err(WebError::Internal)?
            .map(|t| t.name),
        TenantBinding::Global => None,
    };
    let body = json!({
        "ok": true,
        "tenant_binding": session_binding_json(&next_binding),
        "tenant_name": tenant_name,
        "app_key": next_app_key,
        "app_selection_required": matches!(next_binding, TenantBinding::Tenant { .. })
            && next_app_key.is_none(),
        "expires_at": expires_at_unix,
    });
    json_response_with_cookie(
        StatusCode::OK,
        &body,
        set_session_cookie(&new_id, max_age, cookie.0),
    )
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

                is_super_admin: false,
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
        // Non-platform user needs a membership in multi mode; single mode skips.
        let tenant_scope = Arc::new(crate::tenant::TenantScope::Single);
        let descriptors = vec![forge_kernel::module::ModuleDescriptor::new(
            "forge.module.system",
        )
        .module_kind(forge_kernel::module::ModuleKind::Platform)];
        let surfaces = vec![(
            "forge.module.system".into(),
            forge_admin_runtime::ApplicationSurface {
                title: "platform".into(),
                title_i18n: Default::default(),
                icon: None,
                sort: 0,
                home_path: "/dashboard".into(),
                includes: Default::default(),
            },
        )];
        let app_catalog = Arc::new(
            crate::app_catalog::AppCatalog::build(&descriptors, &surfaces).expect("apps"),
        );
        let product_catalog = crate::product_catalog::ProductCatalog::build(
            vec![crate::product_catalog::Product {
                id: "platform.console".into(),
                title: "Platform".into(),
                apps: vec!["forge.app.platform".into()],
                home_path: "/dashboard".into(),
                ..Default::default()
            }],
            &app_catalog,
        )
        .expect("products");

        let resp = login(
            State(shared_auth(auth)),
            State(catalog),
            State(users.clone() as super::SharedUsers),
            State(sessions.clone() as super::SharedSessions),
            State(captchas),
            State(mfa),
            State(tenant_scope),
            State(app_catalog.clone()),
            State(Arc::new(crate::app_catalog::SingleAppPolicy)
                as crate::app_catalog::SharedAppAccessPolicy),
            State(Arc::new(
                crate::product_catalog::ProductRegistry::from_catalog(product_catalog),
            )),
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
                tenant_id: None,
                global: false,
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

#[cfg(test)]
mod bind_session_tenant_tests {
    use super::{bind_session_tenant, BindSessionTenantIn};
    use crate::catalog::{MemoryCatalog, TenantRecord, TenantStatus, TenantStore};
    use crate::routes::{SecureSessionCookie, SharedCatalog, SharedSessions};
    use crate::tenant::TenantScope;
    use axum::body::to_bytes;
    use axum::extract::State;
    use axum::Json;
    use forge_auth::{
        unix_now, CurrentUser, MemorySessionStore, SessionRecord, SessionStore, TenantBinding,
        UserAccount, UserStatus,
    };
    use forge_kernel::core::{AttrMap, Identity};
    use forge_web_axum::WebError;
    use http::HeaderMap;
    use std::sync::Arc;

    fn headers_same_origin() -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(http::header::HOST, "localhost:3020".parse().unwrap());
        headers.insert(
            http::header::ORIGIN,
            "http://localhost:3020".parse().unwrap(),
        );
        headers
    }

    fn platform_user(session_id: &str) -> CurrentUser {
        let mut attrs = AttrMap::new();
        attrs.insert("tenant", "default");
        CurrentUser {
            session_id: session_id.into(),
            user: UserAccount {
                id: "admin".into(),
                username: "admin".into(),
                password: "x".into(),
                status: UserStatus::Active,
                permissions: vec!["*".into()],
                perm_version: 1,
                deleted: false,
                attrs: attrs.clone(),
                allowed_entries: vec![],
                locale: "zh-CN".into(),
                is_super_admin: true,
            },
            identity: Identity {
                user_id: Some("admin".into()),
                entry: None,
                attrs,
                perm_version: 1,
            },
            tenant: TenantBinding::single_default(),
            app_key: Some("forge.app.mall".into()),
        product_id: None,
        }
    }

    fn global_platform_user(session_id: &str) -> CurrentUser {
        let mut user = platform_user(session_id);
        user.tenant = TenantBinding::Global;
        user
    }

    async fn seed_session(store: &dyn SessionStore, session_id: &str, app_key: Option<&str>) {
        store
            .create(SessionRecord {
                session_id: session_id.into(),
                user_id: "admin".into(),
                permissions: vec!["*".into()],
                perm_version: 1,
                entry_id: Some("admin".into()),
                created_at_unix: unix_now(),
                expires_at_unix: Some(unix_now() + 3600),
                tenant: TenantBinding::single_default(),
                app_key: app_key.map(str::to_string),
            product_id: None,
            })
            .await
            .unwrap();
    }

    async fn catalog_with_tenants() -> SharedCatalog {
        let catalog = MemoryCatalog::shared();
        let now = unix_now();
        catalog
            .save_tenant(TenantRecord {
                id: "default".into(),
                name: "Default".into(),
                status: TenantStatus::Active,
                description: None,
                created_at: now,
                updated_at: now,
            })
            .await
            .unwrap();
        catalog
            .save_tenant(TenantRecord {
                id: "tenant-b".into(),
                name: "Tenant B".into(),
                status: TenantStatus::Active,
                description: None,
                created_at: now,
                updated_at: now,
            })
            .await
            .unwrap();
        catalog
            .save_tenant(TenantRecord {
                id: "disabled".into(),
                name: "Disabled".into(),
                status: TenantStatus::Disabled,
                description: None,
                created_at: now,
                updated_at: now,
            })
            .await
            .unwrap();
        catalog
    }

    #[tokio::test]
    async fn bind_rejects_missing_origin() {
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        let catalog = catalog_with_tenants().await;
        seed_session(sessions.as_ref(), "s1", None).await;
        let err = bind_session_tenant(
            platform_user("s1"),
            HeaderMap::new(),
            State(sessions),
            State(catalog),
            State(Arc::new(TenantScope::Multi)),
            State(SecureSessionCookie(false)),
            Json(BindSessionTenantIn {
                tenant_id: Some("tenant-b".into()),
                global: false,
            }),
        )
        .await
        .expect_err("origin required");
        assert!(matches!(err, WebError::Forbidden(_)), "{err:?}");
    }

    #[tokio::test]
    async fn bind_rejects_disabled_tenant() {
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        let catalog = catalog_with_tenants().await;
        seed_session(sessions.as_ref(), "s1", None).await;
        let err = bind_session_tenant(
            platform_user("s1"),
            headers_same_origin(),
            State(sessions),
            State(catalog),
            State(Arc::new(TenantScope::Multi)),
            State(SecureSessionCookie(false)),
            Json(BindSessionTenantIn {
                tenant_id: Some("disabled".into()),
                global: false,
            }),
        )
        .await
        .expect_err("disabled");
        assert!(format!("{err:?}").contains("tenant_disabled"), "{err:?}");
    }

    #[tokio::test]
    async fn bind_global_switch_is_rejected() {
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        let catalog = catalog_with_tenants().await;
        seed_session(sessions.as_ref(), "s-old", Some("forge.app.mall")).await;
        let err = bind_session_tenant(
            global_platform_user("s-old"),
            headers_same_origin(),
            State(sessions.clone()),
            State(catalog),
            State(Arc::new(TenantScope::Multi)),
            State(SecureSessionCookie(false)),
            Json(BindSessionTenantIn {
                tenant_id: None,
                global: true,
            }),
        )
        .await
        .expect_err("platform domain never switches tenants");
        assert!(
            matches!(err, WebError::Forbidden(ref code) if code == "platform_domain_required"),
            "{err:?}"
        );
        assert!(sessions.get("s-old").await.unwrap().is_some(), "no rotation");
    }

    #[tokio::test]
    async fn platform_domain_tenant_switch_is_rejected() {
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        let catalog = catalog_with_tenants().await;
        seed_session(sessions.as_ref(), "s-old", Some("forge.app.mall")).await;
        let err = bind_session_tenant(
            global_platform_user("s-old"),
            headers_same_origin(),
            State(sessions.clone()),
            State(catalog),
            State(Arc::new(TenantScope::Multi)),
            State(SecureSessionCookie(false)),
            Json(BindSessionTenantIn {
                tenant_id: Some("default".into()),
                global: false,
            }),
        )
        .await
        .expect_err("platform domain never enters a tenant");
        assert!(
            matches!(err, WebError::Forbidden(ref code) if code == "platform_domain_required"),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn bind_rejects_foreign_tenant_for_non_platform() {
        use crate::catalog::{MembershipStatus, UserTenantMembership};
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        let catalog = catalog_with_tenants().await;
        catalog
            .save_membership(UserTenantMembership {
                scope: crate::catalog::RoleScope::Tenant,
                user_id: "admin".into(),
                tenant_id: Some("default".into()),
                role_ids: vec![],
                dept_id: None,
                permissions: vec![],
                status: MembershipStatus::Active,
                created_at_unix_ms: 0,
            })
            .await
            .unwrap();
        seed_session(sessions.as_ref(), "s1", None).await;
        let mut user = platform_user("s1");
        user.user.is_super_admin = false;
        user.user.permissions = vec!["system.user.access".into()];
        user.user.attrs.insert("tenant", "default");
        let err = bind_session_tenant(
            user,
            headers_same_origin(),
            State(sessions),
            State(catalog),
            State(Arc::new(TenantScope::Multi)),
            State(SecureSessionCookie(false)),
            Json(BindSessionTenantIn {
                tenant_id: Some("tenant-b".into()),
                global: false,
            }),
        )
        .await
        .expect_err("foreign");
        assert!(format!("{err:?}").contains("tenant_forbidden"), "{err:?}");
    }
}

#[cfg(test)]
mod login_binding_tests {
    use super::{login, resolve_login_tenant_binding, LoginIn, PeerAddr};
    use crate::captcha::{CaptchaSettings, MemoryCaptchaStore};
    use crate::catalog::{
        MembershipStatus, MembershipStore, MemoryCatalog, TenantRecord, TenantStatus, TenantStore,
        UserTenantMembership,
    };
    use crate::enterprise_auth::{MemoryMfaPendingStore, MemoryTotpStore, MemoryWebAuthnCredStore};
    use crate::routes::{
        SecureSessionCookie, SharedCaptchas, SharedCatalog, SharedSessions, TrustForwarded,
    };
    use crate::tenant::TenantScope;
    use axum::body::to_bytes;
    use axum::extract::State;
    use axum::response::Response;
    use axum::Json;
    use forge_auth::{
        plaintext_hasher, shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory,
        SessionStore, TenantBinding, UserAccount, UserStatus,
    };
    use forge_kernel::core::AttrMap;
    use forge_module_system_api::{LoginMfaDeps, SharedLoginMfa};
    use forge_web_axum::WebError;
    use std::sync::Arc;

    async fn body_json(resp: Response) -> serde_json::Value {
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.expect("body");
        serde_json::from_slice(&bytes).expect("json body")
    }

    async fn seed_user(
        users: &MemoryUserDirectory,
        hasher: &dyn forge_auth::PasswordHasher,
        id: &str,
        platform: bool,
    ) {
        users
            .upsert(UserAccount {
                id: id.into(),
                username: id.into(),
                password: hasher.hash("secret").expect("hash"),
                status: UserStatus::Active,
                permissions: if platform { vec!["*".into()] } else { vec![] },
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),
                is_super_admin: platform,
            })
            .await
            .expect("save");
    }

    async fn seed_tenant(catalog: &MemoryCatalog, id: &str, status: TenantStatus) {
        let now = forge_auth::unix_now();
        catalog
            .save_tenant(TenantRecord {
                id: id.into(),
                name: id.into(),
                status,
                description: None,
                created_at: now,
                updated_at: now,
            })
            .await
            .unwrap();
    }

    async fn seed_membership(catalog: &MemoryCatalog, user_id: &str, tenant_id: &str) {
        catalog
            .save_membership(UserTenantMembership {
                scope: crate::catalog::RoleScope::Tenant,
                user_id: user_id.into(),
                tenant_id: Some(tenant_id.into()),
                role_ids: vec![],
                dept_id: None,
                permissions: vec![],
                status: MembershipStatus::Active,
                created_at_unix_ms: 0,
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn resolve_zero_memberships_lands_on_global() {
        let catalog = MemoryCatalog::shared();
        seed_tenant(&catalog, "default", TenantStatus::Active).await;
        let account = UserAccount {
            id: "u1".into(),
            username: "u1".into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: vec![],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_super_admin: false,
        };
        let binding = resolve_login_tenant_binding(
            catalog.as_ref(),
            &TenantScope::Multi,
            &account,
            None,
            false,
        )
        .await
        .expect("ok")
        .expect("bound");
        assert_eq!(binding, TenantBinding::Global);
    }

    #[tokio::test]
    async fn resolve_one_membership_binds() {
        let catalog = MemoryCatalog::shared();
        seed_tenant(&catalog, "default", TenantStatus::Active).await;
        seed_membership(&catalog, "u1", "default").await;
        let account = UserAccount {
            id: "u1".into(),
            username: "u1".into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: vec![],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_super_admin: false,
        };
        let binding = resolve_login_tenant_binding(
            catalog.as_ref(),
            &TenantScope::Multi,
            &account,
            None,
            false,
        )
        .await
        .expect("ok")
        .expect("bound");
        assert_eq!(binding, TenantBinding::tenant("default"));
    }

    #[tokio::test]
    async fn resolve_many_returns_picker() {
        let catalog = MemoryCatalog::shared();
        seed_tenant(&catalog, "a", TenantStatus::Active).await;
        seed_tenant(&catalog, "b", TenantStatus::Active).await;
        seed_membership(&catalog, "u1", "a").await;
        seed_membership(&catalog, "u1", "b").await;
        let account = UserAccount {
            id: "u1".into(),
            username: "u1".into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: vec![],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_super_admin: false,
        };
        let selection = resolve_login_tenant_binding(
            catalog.as_ref(),
            &TenantScope::Multi,
            &account,
            None,
            false,
        )
        .await
        .expect("ok")
        .expect_err("picker");
        assert_eq!(selection["tenant_selection_required"], true);
        let tenants = selection["tenants"].as_array().expect("tenants");
        assert_eq!(tenants.len(), 2);
    }

    #[tokio::test]
    async fn resolve_skips_disabled_tenant() {
        let catalog = MemoryCatalog::shared();
        seed_tenant(&catalog, "live", TenantStatus::Active).await;
        seed_tenant(&catalog, "dead", TenantStatus::Disabled).await;
        seed_membership(&catalog, "u1", "live").await;
        seed_membership(&catalog, "u1", "dead").await;
        let account = UserAccount {
            id: "u1".into(),
            username: "u1".into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: vec![],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_super_admin: false,
        };
        let binding = resolve_login_tenant_binding(
            catalog.as_ref(),
            &TenantScope::Multi,
            &account,
            None,
            false,
        )
        .await
        .expect("ok")
        .expect("bound");
        assert_eq!(binding, TenantBinding::tenant("live"));
    }

    #[tokio::test]
    async fn resolve_platform_defaults_global() {
        let catalog = MemoryCatalog::shared();
        let account = UserAccount {
            id: "admin".into(),
            username: "admin".into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: vec!["*".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_super_admin: true,
        };
        let binding = resolve_login_tenant_binding(
            catalog.as_ref(),
            &TenantScope::Multi,
            &account,
            None,
            false,
        )
        .await
        .expect("ok")
        .expect("bound");
        assert_eq!(binding, TenantBinding::Global);
    }

    #[tokio::test]
    async fn resolve_platform_ignores_requested_tenant() {
        let catalog = MemoryCatalog::shared();
        seed_tenant(&catalog, "tenant-b", TenantStatus::Active).await;
        let account = UserAccount {
            id: "admin".into(),
            username: "admin".into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: vec!["*".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_super_admin: true,
        };
        let binding = resolve_login_tenant_binding(
            catalog.as_ref(),
            &TenantScope::Multi,
            &account,
            Some("tenant-b"),
            false,
        )
        .await
        .expect("ok")
        .expect("bound");
        assert_eq!(binding, TenantBinding::Global);
    }

    #[tokio::test]
    async fn login_stamps_global_for_platform_in_multi() {
        let users = Arc::new(MemoryUserDirectory::new());
        let sessions = Arc::new(MemorySessionStore::new());
        let hasher = plaintext_hasher();
        let auth = AuthService::new(users.clone(), sessions.clone()).with_hasher(hasher.clone());
        seed_user(&users, hasher.as_ref(), "admin", true).await;
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let mfa: SharedLoginMfa = Arc::new(LoginMfaDeps {
            totp: Arc::new(MemoryTotpStore::new()),
            pending: Arc::new(MemoryMfaPendingStore::new()),
            sessions: sessions.clone(),
            webauthn_creds: Arc::new(MemoryWebAuthnCredStore::new()),
        });
        let captchas: SharedCaptchas = Arc::new(CaptchaSettings::new(
            Arc::new(MemoryCaptchaStore::new()),
            false,
        ));
        let descriptors = vec![forge_kernel::module::ModuleDescriptor::new(
            "forge.module.system",
        )
        .module_kind(forge_kernel::module::ModuleKind::Platform)];
        let surfaces = vec![(
            "forge.module.system".into(),
            forge_admin_runtime::ApplicationSurface {
                title: "platform".into(),
                title_i18n: Default::default(),
                icon: None,
                sort: 0,
                home_path: "/dashboard".into(),
                includes: Default::default(),
            },
        )];
        let app_catalog = Arc::new(
            crate::app_catalog::AppCatalog::build(&descriptors, &surfaces).expect("apps"),
        );
        let product_catalog = crate::product_catalog::ProductCatalog::build(
            vec![crate::product_catalog::Product {
                id: "platform.console".into(),
                title: "Platform".into(),
                apps: vec!["forge.app.platform".into()],
                home_path: "/dashboard".into(),
                ..Default::default()
            }],
            &app_catalog,
        )
        .expect("products");
        let resp = login(
            State(shared_auth(auth)),
            State(catalog),
            State(users.clone() as super::SharedUsers),
            State(sessions.clone() as SharedSessions),
            State(captchas),
            State(mfa),
            State(Arc::new(TenantScope::Multi)),
            State(app_catalog.clone()),
            State(Arc::new(crate::app_catalog::SingleAppPolicy)
                as crate::app_catalog::SharedAppAccessPolicy),
            State(Arc::new(
                crate::product_catalog::ProductRegistry::from_catalog(product_catalog),
            )),
            State(SecureSessionCookie(false)),
            State(TrustForwarded(false)),
            PeerAddr(None),
            http::HeaderMap::new(),
            Json(LoginIn {
                username: "admin".into(),
                password: "secret".into(),
                entry: None,
                captcha_id: None,
                captcha_code: None,
                tenant_id: None,
                global: false,
            }),
        )
        .await
        .expect("login");
        let body = body_json(resp).await;
        assert_eq!(body["tenant_binding"]["kind"], "global");
        let list = sessions.list_sessions().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].tenant, TenantBinding::Global);
    }
}
