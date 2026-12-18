//! API key management (self-service + system.apikey.manage).

use super::{require_perm, SharedUsers};
use crate::enterprise_auth::SharedApiKeys;
use axum::extract::{Path, State};
use axum::Json;
use forge_auth::CurrentUser;
use forge_kernel::core::{permission_pattern_is_valid, permissions_grant};
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
pub(super) struct IssueIn {
    scopes: Vec<String>,
    expires_at: Option<u64>,
    /// Required when `scopes` is empty: inherit the actor's full permission set.
    #[serde(default)]
    inherit_permissions: bool,
    /// Optional actor override (requires system.apikey.manage).
    actor: Option<String>,
    /// Platform admins may scope the key to a tenant; omitted = deployment key.
    tenant_id: Option<String>,
    /// Optional tenant-product instance the key is confined to.
    #[serde(default)]
    tenant_product_id: Option<String>,
    /// Optional feature (application) the key is confined to.
    #[serde(default)]
    feature: Option<String>,
}

fn can_manage_others(user: &CurrentUser) -> bool {
    forge_auth::has_permission(user, "system.apikey.manage")
        || forge_auth::has_permission(user, "*")
}

fn tenant_scope_for(
    user: &CurrentUser,
    requested: Option<&str>,
) -> Result<forge_contracts::capability::TenantScope, WebError> {
    use forge_contracts::capability::TenantScope;
    if crate::tenant::is_super_admin_actor(user) {
        return TenantScope::from_raw(requested).map_err(WebError::BadRequest);
    }
    match &user.tenant {
        forge_auth::TenantBinding::Tenant { tenant_id } => {
            if requested.is_some_and(|value| value.trim() != tenant_id.as_str()) {
                return Err(WebError::Forbidden("tenant_forbidden".into()));
            }
            TenantScope::from_raw(Some(tenant_id.as_str())).map_err(WebError::BadRequest)
        }
        forge_auth::TenantBinding::Global => Err(WebError::Forbidden("tenant_required".into())),
    }
}

pub(super) async fn list_keys(
    user: CurrentUser,
    State(keys): State<SharedApiKeys>,
) -> Result<Json<Value>, WebError> {
    let rows = keys
        .list_for_actor(&user.user.id)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "data": rows.iter().map(|m| json!({
            "id": m.id,
            "actor": m.actor,
            "scopes": m.scopes,
            "expires_at": m.expires_at,
            "last_used_at": m.last_used_at,
        })).collect::<Vec<_>>(),
    })))
}

/// Issue an API key for the caller (or, with `system.apikey.manage`, for
/// `actor`).
///
/// Every scope must be a publishable pattern, held by the target account and
/// covered by the issuer — an issuer can never mint a key wider than its own
/// grants. Issuing for someone else additionally requires the issuer to cover
/// the target's whole permission set (so a `*` target needs a `*` issuer).
pub(super) async fn issue_key(
    user: CurrentUser,
    State(keys): State<SharedApiKeys>,
    State(users): State<SharedUsers>,
    Json(input): Json<IssueIn>,
) -> Result<Json<Value>, WebError> {
    let actor = if let Some(other) = input.actor.as_deref() {
        require_perm(&user, "system.apikey.manage")?;
        other.to_string()
    } else {
        user.user.id.clone()
    };
    let account = users
        .find_by_id(&actor)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    let target_permissions = account.permissions.clone();
    let issuer_permissions = user.permission_codes().to_vec();
    let scopes = input.scopes;
    let inherit = input.inherit_permissions;
    // Shape checks first: a malformed body is a 400, never a coverage 403.
    if scopes.is_empty() && !inherit {
        return Err(WebError::BadRequest(
            "scopes required (or set inherit_permissions=true for full actor permissions)".into(),
        ));
    }
    if !scopes.is_empty() && inherit {
        return Err(WebError::BadRequest(
            "inherit_permissions cannot be combined with explicit scopes".into(),
        ));
    }
    for scope in &scopes {
        if scope.is_empty() {
            return Err(WebError::BadRequest("empty scope".into()));
        }
        if !permission_pattern_is_valid(scope) {
            return Err(WebError::BadRequest(format!(
                "invalid scope pattern: {scope}"
            )));
        }
    }
    // Issuing for someone else requires covering the target's whole set.
    if input.actor.is_some()
        && !crate::actor_covers(
            issuer_permissions.iter().map(String::as_str),
            target_permissions.iter().map(String::as_str),
        )
    {
        return Err(WebError::Forbidden("api_key_scope_escalation".into()));
    }
    // Each scope must be a valid pattern, held by the target account and
    // covered by the issuer's session — a key is never wider than the caller.
    for scope in &scopes {
        if !permissions_grant(target_permissions.iter().map(String::as_str), scope) {
            return Err(WebError::Forbidden(format!("scope not held: {scope}")));
        }
        if !permissions_grant(issuer_permissions.iter().map(String::as_str), scope) {
            return Err(WebError::Forbidden("api_key_scope_escalation".into()));
        }
    }
    let issued = keys
        .issue_scoped(
            &actor,
            scopes,
            input.expires_at,
            tenant_scope_for(&user, input.tenant_id.as_deref())?,
            input.tenant_product_id.clone(),
            input.feature.clone(),
        )
        .await
        .map_err(WebError::Internal)?;
    let warning = if inherit {
        Some("empty scopes inherit the actor's full permissions until revoke")
    } else if input.expires_at.is_none() {
        Some("no expires_at set; key does not expire until revoked")
    } else {
        None
    };
    Ok(Json(json!({
        "plaintext": issued.plaintext,
        "warning": warning,
        "data": {
            "id": issued.metadata.id,
            "actor": issued.metadata.actor,
            "scopes": issued.metadata.scopes,
            "tenant_product_id": issued.metadata.tenant_product_id,
            "feature": issued.metadata.feature,
            "expires_at": issued.metadata.expires_at,
            "inherit_permissions": inherit,
        }
    })))
}

pub(super) async fn revoke_key(
    user: CurrentUser,
    State(keys): State<SharedApiKeys>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let actor_filter = if can_manage_others(&user) {
        None
    } else {
        Some(user.user.id.as_str())
    };
    keys.revoke(&id, actor_filter)
        .await
        .map_err(WebError::BadRequest)?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enterprise_auth::MemoryApiKeyStore;
    use forge_auth::{MemoryUserDirectory, UserAccount, UserDirectory, UserStatus};
    use forge_kernel::core::{AttrMap, Identity};
    use std::sync::Arc;

    fn account(id: &str, permissions: &[&str]) -> UserAccount {
        UserAccount {
            id: id.into(),
            username: id.into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: permissions.iter().map(|p| (*p).to_string()).collect(),
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
            is_super_admin: false,
        }
    }

    fn actor(id: &str, permissions: &[&str]) -> CurrentUser {
        let user = account(id, permissions);
        CurrentUser {
            session_id: "s1".into(),
            identity: Identity {
                user_id: Some(id.into()),
                entry: None,
                attrs: AttrMap::new(),
                perm_version: 1,
            },
            user,

            tenant: forge_auth::TenantBinding::single_default(),
            product_id: None,
            effective_permissions: None,
        }
    }

    fn keys() -> SharedApiKeys {
        Arc::new(MemoryApiKeyStore::new(b"test-pepper")) as SharedApiKeys
    }

    /// Directory seeded with `target`; the issuer is only ever a session.
    async fn users_with(target: UserAccount) -> SharedUsers {
        let dir = MemoryUserDirectory::new();
        dir.save(target).await.expect("save target");
        Arc::new(dir) as SharedUsers
    }

    fn input(scopes: &[&str], inherit: bool, actor: Option<&str>) -> IssueIn {
        IssueIn {
            scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
            expires_at: None,
            inherit_permissions: inherit,
            actor: actor.map(str::to_string),
            tenant_id: None,
            tenant_product_id: None,
            feature: None,
        }
    }

    fn expect_err(result: Result<Json<Value>, WebError>) -> String {
        format!("{:?}", result.expect_err("expected an error"))
    }

    fn expect_forbidden(result: Result<Json<Value>, WebError>) -> String {
        match result.expect_err("expected Forbidden") {
            WebError::Forbidden(code) => code,
            other => panic!("expected WebError::Forbidden, got {other:?}"),
        }
    }

    fn expect_bad_request(result: Result<Json<Value>, WebError>) -> String {
        match result.expect_err("expected BadRequest") {
            WebError::BadRequest(msg) => msg,
            other => panic!("expected WebError::BadRequest, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn actor_override_requires_target_coverage() {
        let users = users_with(account("bob", &["system.role.access"])).await;
        let issuer = actor("alice", &["system.apikey.manage", "system.user.access"]);
        let err = expect_err(
            issue_key(
                issuer,
                State(keys()),
                State(users),
                Json(input(&["system.role.access"], false, Some("bob"))),
            )
            .await,
        );
        assert!(err.contains("api_key_scope_escalation"), "{err}");
    }

    #[tokio::test]
    async fn star_target_requires_star_issuer() {
        let users = users_with(account("bob", &["*"])).await;
        let issuer = actor("alice", &["system.apikey.manage", "system.*"]);
        let err = expect_err(
            issue_key(
                issuer,
                State(keys()),
                State(users),
                Json(input(&["system.user.access"], false, Some("bob"))),
            )
            .await,
        );
        assert!(err.contains("api_key_scope_escalation"), "{err}");
    }

    #[tokio::test]
    async fn star_issuer_may_issue_for_star_target() {
        let users = users_with(account("bob", &["*"])).await;
        let issuer = actor("alice", &["*"]);
        let ok = issue_key(
            issuer,
            State(keys()),
            State(users),
            Json(input(&["system.user.access"], false, Some("bob"))),
        )
        .await
        .expect("star issuer covers star target");
        assert_eq!(ok.0["data"]["actor"], "bob");
    }

    #[tokio::test]
    async fn inherit_for_other_requires_coverage() {
        let users = users_with(account("bob", &["system.user.access"])).await;
        let issuer = actor("alice", &["system.apikey.manage"]);
        let err = expect_err(
            issue_key(
                issuer,
                State(keys()),
                State(users),
                Json(input(&[], true, Some("bob"))),
            )
            .await,
        );
        assert!(err.contains("api_key_scope_escalation"), "{err}");
    }

    #[tokio::test]
    async fn actor_override_still_requires_manage_permission() {
        let users = users_with(account("bob", &["system.user.access"])).await;
        let issuer = actor("alice", &["system.user.access"]);
        let err = expect_err(
            issue_key(
                issuer,
                State(keys()),
                State(users),
                Json(input(&["system.user.access"], false, Some("bob"))),
            )
            .await,
        );
        assert!(err.contains("missing permission"), "{err}");
    }

    #[tokio::test]
    async fn scope_pattern_must_be_publishable() {
        let users = users_with(account("alice", &["system.apikey.manage"])).await;
        let issuer = actor("alice", &["system.apikey.manage"]);
        let err = expect_err(
            issue_key(
                issuer,
                State(keys()),
                State(users),
                Json(input(&["system.*.access"], false, None)),
            )
            .await,
        );
        assert!(err.contains("invalid scope pattern"), "{err}");
    }

    #[tokio::test]
    async fn scope_must_be_held_by_target() {
        let users = users_with(account("bob", &["system.user.access"])).await;
        let issuer = actor("alice", &["*"]);
        let err = expect_err(
            issue_key(
                issuer,
                State(keys()),
                State(users),
                Json(input(&["system.role.access"], false, Some("bob"))),
            )
            .await,
        );
        assert!(err.contains("scope not held: system.role.access"), "{err}");
    }

    /// A stale session must not mint a key wider than the session's own grants,
    /// even when the persisted account holds more.
    #[tokio::test]
    async fn stale_session_cannot_issue_scope_it_does_not_hold() {
        let users = users_with(account(
            "alice",
            &["system.apikey.manage", "system.role.access"],
        ))
        .await;
        let issuer = actor("alice", &["system.apikey.manage"]);
        let err = expect_err(
            issue_key(
                issuer,
                State(keys()),
                State(users),
                Json(input(&["system.role.access"], false, None)),
            )
            .await,
        );
        assert!(err.contains("api_key_scope_escalation"), "{err}");
    }

    #[tokio::test]
    async fn self_issue_keeps_existing_validation() {
        let users = users_with(account("alice", &["system.apikey.manage"])).await;
        let issuer = actor("alice", &["system.apikey.manage"]);
        let empty = expect_err(
            issue_key(
                issuer.clone(),
                State(keys()),
                State(users.clone()),
                Json(input(&[], false, None)),
            )
            .await,
        );
        assert!(empty.contains("scopes required"), "{empty}");

        let mixed = expect_err(
            issue_key(
                issuer.clone(),
                State(keys()),
                State(users.clone()),
                Json(input(&["system.apikey.manage"], true, None)),
            )
            .await,
        );
        assert!(mixed.contains("cannot be combined"), "{mixed}");

        let ok = issue_key(
            issuer,
            State(keys()),
            State(users),
            Json(input(&[], true, None)),
        )
        .await
        .expect("inherit for self");
        assert_eq!(ok.0["data"]["inherit_permissions"], true);
    }

    /// A malformed body must be a 400, even when the actor override would also
    /// fail the coverage gate.
    #[tokio::test]
    async fn shape_errors_precede_coverage_for_actor_override() {
        let users = users_with(account("bob", &["*"])).await;
        let issuer = actor("alice", &["system.apikey.manage"]);
        let missing = expect_bad_request(
            issue_key(
                issuer.clone(),
                State(keys()),
                State(users.clone()),
                Json(input(&[], false, Some("bob"))),
            )
            .await,
        );
        assert!(missing.contains("scopes required"), "{missing}");

        let malformed = expect_bad_request(
            issue_key(
                issuer,
                State(keys()),
                State(users),
                Json(input(&["system.*.access"], false, Some("bob"))),
            )
            .await,
        );
        assert!(
            malformed.contains("invalid scope pattern: system.*.access"),
            "{malformed}"
        );
    }

    /// Self-issue: the per-scope issuer check is the only guard, so a narrow
    /// session cannot mint a `*` key from a `*` account.
    #[tokio::test]
    async fn self_issue_wildcard_scope_requires_wildcard_session() {
        let users = users_with(account("alice", &["*"])).await;
        let issuer = actor("alice", &["system.apikey.manage"]);
        let code = expect_forbidden(
            issue_key(
                issuer,
                State(keys()),
                State(users),
                Json(input(&["*"], false, None)),
            )
            .await,
        );
        assert_eq!(code, "api_key_scope_escalation");
    }

    #[tokio::test]
    async fn self_issue_wildcard_scope_allowed_for_star_session() {
        let users = users_with(account("alice", &["*"])).await;
        let issuer = actor("alice", &["*"]);
        let ok = issue_key(
            issuer,
            State(keys()),
            State(users),
            Json(input(&["*"], false, None)),
        )
        .await
        .expect("star session and star account may self-issue *");
        assert_eq!(ok.0["data"]["scopes"][0], "*");
    }

    /// Pattern scopes are matched literally by the target and by prefix
    /// coverage on the issuer side.
    #[tokio::test]
    async fn pattern_scope_allowed_when_issuer_covers_prefix() {
        let users = users_with(account("alice", &["system.user.*"])).await;
        let issuer = actor("alice", &["system.*"]);
        let ok = issue_key(
            issuer,
            State(keys()),
            State(users),
            Json(input(&["system.user.*"], false, None)),
        )
        .await
        .expect("system.* session covers a system.user.* scope");
        assert_eq!(ok.0["data"]["scopes"][0], "system.user.*");
    }

    #[tokio::test]
    async fn concrete_scope_allowed_under_wildcard_target() {
        let users = users_with(account("alice", &["system.*"])).await;
        let issuer = actor("alice", &["system.*"]);
        let ok = issue_key(
            issuer,
            State(keys()),
            State(users),
            Json(input(&["system.user.access"], false, None)),
        )
        .await
        .expect("system.* target and issuer cover a concrete scope");
        assert_eq!(ok.0["data"]["scopes"][0], "system.user.access");
    }
}
