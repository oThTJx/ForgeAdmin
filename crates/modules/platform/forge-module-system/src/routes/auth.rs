//! Auth routes: login, me, logout, change password, locale, session tenant bind.

use super::{apps, PeerAddr};
use super::{
    mfa, public_user, return_session_token, LoginServices, SecureSessionCookie, SharedCaptchas,
    SharedCatalog, SharedHasher, SharedSessions, SharedUsers,
};
use crate::captcha::{CaptchaChallenge, CAPTCHA_TTL_SECS, PASS_MARK};
use crate::catalog::{LoginLogRecord, RoleScope, TenantStatus, UserTenantMembership};
use crate::enterprise_auth::SharedTotpStore;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use forge_auth::{
    clear_session_cookie, infer_session_shell, new_session_id, set_session_cookie, unix_now,
    CurrentUser, SessionRecord, SharedAuth, TenantBinding, UserAccount,
};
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

/// Bootstrap / invite attr: truthy → client must change password before other admin APIs.
pub(super) fn must_change_password(user: &UserAccount) -> bool {
    matches!(
        user.attrs.get("must_change_password").map(str::trim),
        Some("1" | "true" | "yes")
    )
}

/// Shell fields shared by login / MFA / `/auth/me` (design §4.3).
pub(super) fn session_shell_fields(session: &SessionRecord, must_change: bool) -> Value {
    json!({
        "scope": session.scope.as_str(),
        "identity_domain": session.identity_domain.as_str(),
        "product_id": session.product_id,
        "tenant_product_id": session.tenant_product_id,
        "tenant_id": session.tenant.as_tenant_id(),
        "must_change_password": must_change,
        "impersonating": session.impersonation.is_some(),
        "impersonation": session.impersonation.as_ref().map(|grant| json!({
            "actor_user_id": grant.actor_user_id,
            "reason": grant.reason,
            "ticket": grant.ticket,
            "read_only": grant.read_only,
            "expires_at_unix": grant.expires_at_unix,
        })),
    })
}

#[cfg(test)]
mod shell_field_tests {
    use super::session_shell_fields;
    use forge_auth::{ImpersonationGrant, SessionRecord, TenantBinding};

    #[test]
    fn shell_fields_expose_impersonation_state() {
        let base = SessionRecord::build(
            "s",
            "u",
            vec![],
            1,
            None,
            0,
            None,
            TenantBinding::tenant("acme"),
            None,
        )
        .unwrap();
        assert_eq!(session_shell_fields(&base, false)["impersonating"], false);

        let grant =
            ImpersonationGrant::new("actor", "acme", None, "why", "T-1", true, 10, 60).unwrap();
        let session = base.with_impersonation(grant).unwrap();
        let shell = session_shell_fields(&session, false);
        assert_eq!(shell["impersonating"], true);
        assert_eq!(shell["impersonation"]["ticket"], "T-1");
        assert_eq!(shell["impersonation"]["read_only"], true);
        assert_eq!(shell["impersonation"]["actor_user_id"], "actor");
    }
}

fn merge_shell_fields(target: &mut Value, session: &SessionRecord, must_change: bool) {
    if let Some(obj) = target.as_object_mut() {
        if let Some(shell) = session_shell_fields(session, must_change).as_object() {
            for (key, value) in shell {
                obj.insert(key.clone(), value.clone());
            }
        }
    }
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
    State(oidc): State<super::oidc_callback::SharedOidc>,
    State(saml): State<crate::saml::SharedSaml>,
) -> Result<Json<Value>, WebError> {
    Ok(Json(json!({
        "captcha_required": captchas.required,
        // Federated entries are advertised only when configured, so the login
        // page never shows a button that dead-ends.
        "oidc_enabled": oidc.0.is_some(),
        "saml_enabled": saml.0.is_some(),
    })))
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

/// Reject control-shell bindings when the binary stripped `platform-console`.
pub(crate) fn ensure_control_shell_available(binding: &TenantBinding) -> Result<(), WebError> {
    if matches!(binding, TenantBinding::Global) && !crate::control_shell_available() {
        return Err(WebError::Forbidden("control_shell_unavailable".into()));
    }
    Ok(())
}

/// Resolve the session tenant binding at login (ADR-031 / MT1 Task 4).
async fn resolve_login_tenant_binding(
    catalog: &dyn crate::catalog::CatalogStore,
    tenant_scope: &crate::tenant::TenantScope,
    account: &forge_auth::UserAccount,
    requested_tenant: Option<&str>,
    request_global: bool,
) -> Result<Result<TenantBinding, Value>, WebError> {
    use crate::catalog::{RoleScope, TenantStatus};

    // Domain rule: no tenant-domain membership → deployment principal → Global
    // (control). Empty memberships keep the legacy platform-principal shape;
    // deployment-scope rows (tenant_id=None) are the explicit form. Strip SKUs
    // without `platform-console` reject that landing (design §4.3).
    let memberships = catalog
        .list_memberships_for_user(account.id.clone())
        .await
        .map_err(WebError::Internal)?;
    let has_tenant_membership = memberships.iter().any(|row| {
        row.scope == RoleScope::Tenant
            || row
                .tenant_id
                .as_deref()
                .is_some_and(|tenant| !tenant.trim().is_empty())
    });
    if !has_tenant_membership {
        ensure_control_shell_available(&TenantBinding::Global)?;
        return Ok(Ok(TenantBinding::Global));
    }

    if !tenant_scope.is_multi() {
        return Ok(Ok(TenantBinding::single_default()));
    }
    let _ = (requested_tenant, request_global);

    let memberships = catalog
        .list_active_memberships_for_user(account.id.clone())
        .await
        .map_err(WebError::Internal)?;
    // Only tenant-domain rows bind a session: a deployment membership has no
    // tenant to bind to (platform users land on `Global` above).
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
    State(services): State<LoginServices>,
    PeerAddr(peer): PeerAddr,
    headers: http::HeaderMap,
    Json(input): Json<LoginIn>,
) -> Result<Response, WebError> {
    let LoginServices {
        auth,
        catalog,
        users,
        sessions,
        captchas,
        mfa,
        tenant_scope,
        products,
        cookie,
        trust,
    } = services;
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
                .append_login_log(login_log(
                    input.username,
                    None,
                    false,
                    "captcha invalid",
                    input.entry,
                    None,
                ))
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
            if matches!(
                account.attrs.get("pending_activation").map(str::trim),
                Some("1" | "true" | "yes")
            ) {
                let _ = auth.logout(&session.session_id).await;
                record_domain_failure(DOMAIN_LOGIN);
                return Err(WebError::Forbidden("account_not_activated".into()));
            }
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
                        .append_login_log(login_log(
                            input.username,
                            Some(session.user_id),
                            false,
                            "tenant_selection_required",
                            input.entry,
                            None,
                        ))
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
                    .append_login_log(login_log(
                        input.username,
                        Some(session.user_id),
                        false,
                        "mfa_required",
                        input.entry,
                        Some(&binding),
                    ))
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

            // Triple-shell login (§4.3): deployment → control (no product);
            // tenant → tenant_base (no auto product bind). Product entry is a
            // later shell switch; empty product grants do not fail login.
            let product_cards = match &binding {
                TenantBinding::Global => Vec::new(),
                TenantBinding::Tenant { .. } => {
                    products
                        .ensure_fresh(std::time::Duration::from_secs(5))
                        .await
                        .map_err(WebError::Internal)?;
                    let product_catalog = products.snapshot();
                    apps::resolve_login_product_binding(
                        catalog.as_ref(),
                        product_catalog.as_ref(),
                        &account,
                        &binding,
                    )
                    .await
                    .map(|outcome| outcome.products)
                    .unwrap_or_default()
                }
            };

            // Stamp the binding on the just-created session (login defaults to single).
            let mut bound = session.clone();
            bound.tenant = binding.clone();
            bound.product_id = None;
            let bound = bound.with_inferred_shell().map_err(WebError::Internal)?;
            sessions
                .create(bound.clone())
                .await
                .map_err(WebError::from)?;

            let _ = catalog
                .append_login_log(login_log(
                    input.username,
                    Some(session.user_id.clone()),
                    true,
                    "ok",
                    session.entry_id.clone(),
                    Some(&binding),
                ))
                .await;
            let max_age = bound
                .expires_at_unix
                .map(|exp| exp.saturating_sub(unix_now()))
                .unwrap_or(60 * 60 * 12);
            let mut body = json!({
                "expires_at": bound.expires_at_unix,
                "tenant_binding": session_binding_json(&binding),
                "products": product_cards,
                "product_selection_required": false,
            });
            merge_shell_fields(&mut body, &bound, must_change_password(&account));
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
                .append_login_log(login_log(
                    input.username,
                    None,
                    false,
                    e.to_string(),
                    input.entry,
                    None,
                ))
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

fn login_log_scope(binding: &TenantBinding) -> (RoleScope, Option<String>) {
    match binding {
        TenantBinding::Global => (RoleScope::Deployment, None),
        TenantBinding::Tenant { tenant_id } => (RoleScope::Tenant, Some(tenant_id.clone())),
    }
}

fn login_log(
    username: String,
    user_id: Option<String>,
    success: bool,
    message: impl Into<String>,
    entry: Option<String>,
    binding: Option<&TenantBinding>,
) -> LoginLogRecord {
    let (data_scope, tenant_id) = match binding {
        Some(binding) => login_log_scope(binding),
        // Pre-binding failures (captcha / bad password) land in the deployment
        // domain so tenant shells never see anonymous probes.
        None => (RoleScope::Deployment, None),
    };
    LoginLogRecord {
        id: Uuid::new_v4().to_string(),
        username,
        user_id,
        success,
        message: message.into(),
        at_unix: unix_now(),
        entry,
        data_scope,
        tenant_id,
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
    if let Some(obj) = body.as_object_mut() {
        // UI visibility follows the same request-scoped effective permissions
        // the API guards use (shell ceiling ∩ role grants).
        obj.insert("permissions".into(), json!(user.permission_codes()));
    }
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
        obj.insert(
            "domain".into(),
            json!(match user.tenant {
                TenantBinding::Global => "platform",
                TenantBinding::Tenant { .. } => "tenant",
            }),
        );
        let (scope, identity_domain) =
            infer_session_shell(&user.tenant, user.product_id.as_deref())
                .map_err(WebError::Internal)?;
        obj.insert("scope".into(), json!(scope.as_str()));
        obj.insert("identity_domain".into(), json!(identity_domain.as_str()));
        obj.insert("tenant_id".into(), json!(user.tenant.as_tenant_id()));
        obj.insert(
            "must_change_password".into(),
            json!(must_change_password(&user.user)),
        );
        let product_cards = match &user.tenant {
            TenantBinding::Global => Vec::new(),
            TenantBinding::Tenant { tenant_id } => {
                let _ = products
                    .ensure_fresh(std::time::Duration::from_secs(5))
                    .await;
                let product_catalog = products.snapshot();
                apps::resolve_login_product_binding(
                    catalog.as_ref(),
                    product_catalog.as_ref(),
                    &user.user,
                    &TenantBinding::tenant(tenant_id.as_str()),
                )
                .await
                .map(|binding| binding.products)
                .unwrap_or_default()
            }
        };
        obj.insert("product_id".into(), json!(user.product_id));
        obj.insert("tenant_product_id".into(), json!(user.tenant_product_id()));
        obj.insert("products".into(), json!(product_cards));
        // Product picker is an explicit shell switch, not forced on me/login.
        obj.insert("product_selection_required".into(), json!(false));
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
/// Rotates the session id, validates Origin/Referer, clears the product scope,
/// and reloads membership permissions when a membership store is available
/// (Task 5).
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
        .ok_or(WebError::NotFound)?;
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
    // Re-resolve tenant authority from the target membership, never from the
    // account-level union of every tenant.
    let rotated = SessionRecord::build(
        new_id.clone(),
        current.user_id,
        Vec::new(),
        user.user.perm_version,
        current.entry_id,
        now,
        expires_at_unix,
        next_binding.clone(),
        None,
    )
    .map_err(WebError::BadRequest)?
    // Switching tenant does not reset a verified factor: the person is the same.
    .with_mfa_verified(current.mfa_verified);
    sessions
        .create(rotated.clone())
        .await
        .map_err(WebError::from)?;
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
    let mut body = json!({
        "ok": true,
        "tenant_binding": session_binding_json(&next_binding),
        "tenant_name": tenant_name,
        "product_selection_required": false,
        "expires_at": expires_at_unix,
    });
    merge_shell_fields(&mut body, &rotated, must_change_password(&user.user));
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
    // Bootstrap / invite flag: clear after a successful change so admin APIs unlock.
    account.attrs.remove("must_change_password");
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
    use crate::routes::{LoginServices, SecureSessionCookie, TrustForwarded};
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

    // Platform (Global) binding login is refused when a product SKU strips the
    // control shell (see `ensure_control_shell_available`), so this case only
    // exists in builds that keep `platform-console`.
    #[cfg(feature = "platform-console")]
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
        let descriptors = vec![
            forge_kernel::module::ModuleDescriptor::new("forge.module.system")
                .module_kind(forge_kernel::module::ModuleKind::Platform),
        ];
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
        let app_catalog =
            Arc::new(crate::app_catalog::AppCatalog::build(&descriptors, &surfaces).expect("apps"));
        let product_catalog = crate::product_catalog::ProductCatalog::build(
            vec![crate::product_catalog::Product {
                id: "commerce.suite".into(),
                title: "Platform".into(),
                apps: vec!["forge.app.platform".into()],
                home_path: "/dashboard".into(),
                ..Default::default()
            }],
            &app_catalog,
        )
        .expect("products");

        let resp = login(
            State(LoginServices {
                auth: shared_auth(auth),
                catalog,
                users: users.clone() as super::SharedUsers,
                sessions: sessions.clone() as super::SharedSessions,
                captchas,
                mfa,
                tenant_scope,
                products: Arc::new(crate::product_catalog::ProductRegistry::from_catalog(
                    product_catalog,
                )),
                cookie: SecureSessionCookie(false),
                trust: TrustForwarded(false),
            }),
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
            product_id: Some("commerce.suite".into()),
            effective_permissions: None,
        }
    }

    fn global_platform_user(session_id: &str) -> CurrentUser {
        let mut user = platform_user(session_id);
        user.tenant = TenantBinding::Global;
        user
    }

    async fn seed_session(store: &dyn SessionStore, session_id: &str, product: Option<&str>) {
        store
            .create(
                SessionRecord::build(
                    session_id,
                    "admin",
                    vec!["*".into()],
                    1,
                    Some("admin".into()),
                    unix_now(),
                    Some(unix_now() + 3600),
                    TenantBinding::single_default(),
                    product.map(str::to_string),
                )
                .unwrap(),
            )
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
        seed_session(sessions.as_ref(), "s-old", Some("commerce.suite")).await;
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
        assert!(
            sessions.get("s-old").await.unwrap().is_some(),
            "no rotation"
        );
    }

    #[tokio::test]
    async fn platform_domain_tenant_switch_is_rejected() {
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        let catalog = catalog_with_tenants().await;
        seed_session(sessions.as_ref(), "s-old", Some("commerce.suite")).await;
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

    /// A tenant switch is tenant-specific: the product scope is cleared so the
    /// client re-picks a product, and the response carries no application data.
    #[tokio::test]
    async fn switch_tenant_clears_the_product_scope() {
        use crate::catalog::{MembershipStatus, UserTenantMembership};
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        let catalog = catalog_with_tenants().await;
        catalog
            .save_membership(UserTenantMembership {
                scope: crate::catalog::RoleScope::Tenant,
                user_id: "admin".into(),
                tenant_id: Some("tenant-b".into()),
                role_ids: vec![],
                dept_id: None,
                permissions: vec!["*".into()],
                status: MembershipStatus::Active,
                created_at_unix_ms: 0,
            })
            .await
            .unwrap();
        seed_session(sessions.as_ref(), "s1", Some("commerce.suite")).await;

        let resp = bind_session_tenant(
            platform_user("s1"),
            headers_same_origin(),
            State(sessions.clone()),
            State(catalog),
            State(Arc::new(TenantScope::Multi)),
            State(SecureSessionCookie(false)),
            Json(BindSessionTenantIn {
                tenant_id: Some("tenant-b".into()),
                global: false,
            }),
        )
        .await
        .expect("switch");
        assert_eq!(resp.status(), http::StatusCode::OK);
        let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["product_selection_required"], false);
        assert_eq!(body["scope"], "tenant_base");
        assert_eq!(body["identity_domain"], "tenant");
        assert!(
            body.get("app_key").is_none(),
            "no application field: {body}"
        );
        assert!(
            body.get("app_selection_required").is_none(),
            "old code retired: {body}"
        );

        assert!(sessions.get("s1").await.unwrap().is_none(), "rotated");
        let list = sessions.list_sessions().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].tenant, TenantBinding::tenant("tenant-b"));
        assert!(list[0].product_id.is_none(), "product cleared on switch");
        assert_eq!(list[0].scope.as_str(), "tenant_base");
    }
}

#[cfg(test)]
mod login_binding_tests {
    use super::resolve_login_tenant_binding;
    use crate::catalog::{
        MembershipStatus, MembershipStore, MemoryCatalog, TenantRecord, TenantStatus, TenantStore,
        UserTenantMembership,
    };
    use crate::tenant::TenantScope;
    use forge_auth::{TenantBinding, UserAccount, UserStatus};
    use forge_kernel::core::AttrMap;

    #[cfg(feature = "platform-console")]
    use super::{login, LoginIn, PeerAddr};
    #[cfg(feature = "platform-console")]
    use crate::captcha::{CaptchaSettings, MemoryCaptchaStore};
    #[cfg(feature = "platform-console")]
    use crate::enterprise_auth::{MemoryMfaPendingStore, MemoryTotpStore, MemoryWebAuthnCredStore};
    #[cfg(feature = "platform-console")]
    use crate::routes::{
        LoginServices, SecureSessionCookie, SharedCaptchas, SharedCatalog, SharedSessions,
        TrustForwarded,
    };
    #[cfg(feature = "platform-console")]
    use axum::body::to_bytes;
    #[cfg(feature = "platform-console")]
    use axum::extract::State;
    #[cfg(feature = "platform-console")]
    use axum::response::Response;
    #[cfg(feature = "platform-console")]
    use axum::Json;
    #[cfg(feature = "platform-console")]
    use forge_auth::{
        plaintext_hasher, shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory,
        SessionStore,
    };
    #[cfg(feature = "platform-console")]
    use forge_module_system_api::{LoginMfaDeps, SharedLoginMfa};
    #[cfg(feature = "platform-console")]
    use std::sync::Arc;

    #[cfg(feature = "platform-console")]
    async fn body_json(resp: Response) -> serde_json::Value {
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.expect("body");
        serde_json::from_slice(&bytes).expect("json body")
    }

    #[cfg(feature = "platform-console")]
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

    #[cfg(feature = "platform-console")]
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

    #[cfg(feature = "platform-console")]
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

    /// Single mode must still stamp Global for platform principals: the
    /// deployment console (`require_platform_domain`) only accepts Global, and
    /// data access in single mode stamps `default` via `actor_access` anyway.
    #[cfg(feature = "platform-console")]
    #[tokio::test]
    async fn resolve_platform_in_single_lands_on_global() {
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
            &TenantScope::Single,
            &account,
            None,
            false,
        )
        .await
        .expect("ok")
        .expect("bound");
        assert_eq!(binding, TenantBinding::Global);
    }

    #[cfg(feature = "platform-console")]
    #[tokio::test]
    async fn resolve_deployment_membership_lands_on_global() {
        let catalog = MemoryCatalog::shared();
        catalog
            .save_membership(UserTenantMembership {
                scope: crate::catalog::RoleScope::Deployment,
                user_id: "admin".into(),
                tenant_id: None,
                role_ids: vec![],
                dept_id: None,
                permissions: vec!["*".into()],
                status: MembershipStatus::Active,
                created_at_unix_ms: 0,
            })
            .await
            .expect("membership");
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

    #[cfg(not(feature = "platform-console"))]
    #[tokio::test]
    async fn resolve_platform_rejects_without_console() {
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
        let err = resolve_login_tenant_binding(
            catalog.as_ref(),
            &TenantScope::Multi,
            &account,
            None,
            false,
        )
        .await
        .expect_err("strip SKU must refuse control");
        assert!(
            format!("{err:?}").contains("control_shell_unavailable"),
            "{err:?}"
        );
    }

    #[cfg(not(feature = "platform-console"))]
    #[tokio::test]
    async fn resolve_tenant_member_still_binds_without_console() {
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
    async fn resolve_member_in_single_binds_default() {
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
            &TenantScope::Single,
            &account,
            None,
            false,
        )
        .await
        .expect("ok")
        .expect("bound");
        assert_eq!(binding, TenantBinding::single_default());
    }

    #[cfg(feature = "platform-console")]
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

    #[cfg(feature = "platform-console")]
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
        let descriptors = vec![
            forge_kernel::module::ModuleDescriptor::new("forge.module.system")
                .module_kind(forge_kernel::module::ModuleKind::Platform),
        ];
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
        let app_catalog =
            Arc::new(crate::app_catalog::AppCatalog::build(&descriptors, &surfaces).expect("apps"));
        let product_catalog = crate::product_catalog::ProductCatalog::build(
            vec![crate::product_catalog::Product {
                id: "commerce.suite".into(),
                title: "Platform".into(),
                apps: vec!["forge.app.platform".into()],
                home_path: "/dashboard".into(),
                ..Default::default()
            }],
            &app_catalog,
        )
        .expect("products");
        let resp = login(
            State(LoginServices {
                auth: shared_auth(auth),
                catalog,
                users: users.clone() as super::SharedUsers,
                sessions: sessions.clone() as SharedSessions,
                captchas,
                mfa,
                tenant_scope: Arc::new(TenantScope::Multi),
                products: Arc::new(crate::product_catalog::ProductRegistry::from_catalog(
                    product_catalog,
                )),
                cookie: SecureSessionCookie(false),
                trust: TrustForwarded(false),
            }),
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
        assert_eq!(body["scope"], "control");
        assert_eq!(body["identity_domain"], "deployment");
        assert!(body["product_id"].is_null());
        assert_eq!(body["product_selection_required"], false);
        assert_eq!(body["must_change_password"], false);
        let list = sessions.list_sessions().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].tenant, TenantBinding::Global);
        assert!(list[0].product_id.is_none());
        assert_eq!(list[0].scope.as_str(), "control");
    }

    #[cfg(feature = "platform-console")]
    #[tokio::test]
    async fn login_stamps_global_for_platform_in_single() {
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
        let descriptors = vec![
            forge_kernel::module::ModuleDescriptor::new("forge.module.system")
                .module_kind(forge_kernel::module::ModuleKind::Platform),
        ];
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
        let app_catalog =
            Arc::new(crate::app_catalog::AppCatalog::build(&descriptors, &surfaces).expect("apps"));
        let product_catalog = crate::product_catalog::ProductCatalog::build(
            vec![crate::product_catalog::Product {
                id: "commerce.suite".into(),
                title: "Platform".into(),
                apps: vec!["forge.app.platform".into()],
                home_path: "/dashboard".into(),
                ..Default::default()
            }],
            &app_catalog,
        )
        .expect("products");
        let resp = login(
            State(LoginServices {
                auth: shared_auth(auth),
                catalog,
                users: users.clone() as super::SharedUsers,
                sessions: sessions.clone() as SharedSessions,
                captchas,
                mfa,
                tenant_scope: Arc::new(TenantScope::Single),
                products: Arc::new(crate::product_catalog::ProductRegistry::from_catalog(
                    product_catalog,
                )),
                cookie: SecureSessionCookie(false),
                trust: TrustForwarded(false),
            }),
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
        assert_eq!(
            body["tenant_binding"]["kind"], "global",
            "single-mode platform must bind Global so /admin/tenants passes the domain gate"
        );
        assert_eq!(body["scope"], "control");
        assert_eq!(body["identity_domain"], "deployment");
        assert!(body["product_id"].is_null());
        assert_eq!(body["product_selection_required"], false);
        let list = sessions.list_sessions().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].tenant, TenantBinding::Global);
        assert!(list[0].product_id.is_none());
    }
}
