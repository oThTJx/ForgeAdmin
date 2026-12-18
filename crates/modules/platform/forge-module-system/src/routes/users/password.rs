use super::*;

pub(crate) async fn reset_password(
    user: CurrentUser,
    Path(id): Path<String>,
    State(users): State<SharedUsers>,
    State(catalog): State<SharedCatalog>,
    State(hasher): State<SharedHasher>,
    State(inv): State<SharedInvalidation>,
    State(publisher): State<SharedPublisher>,
    State(audit): State<SharedAudit>,
    State(scope): State<SharedTenantScope>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.update")?;
    let new_password = body
        .get("password")
        .and_then(|v| v.as_str())
        .filter(|p| !p.is_empty())
        .ok_or_else(|| WebError::BadRequest("password required".into()))?;
    forge_auth::validate_password(new_password).map_err(WebError::BadRequest)?;
    let mut account = users
        .find_by_id(&id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    // A reset is a user write: it must not cross the tenant boundary (a foreign
    // password reset would be a full account takeover).
    let access = actor_access(&user, &scope)?;
    if !user_visible_in_access(catalog.as_ref(), access.as_ref(), &account, None).await? {
        return Err(WebError::NotFound);
    }
    if account.is_super_admin && !crate::tenant::is_super_admin_actor(&user) {
        return Err(WebError::Forbidden("platform_admin_required".into()));
    }
    account.password = hasher.hash(new_password).map_err(WebError::from)?;
    let locale = account.locale.clone();
    users.save(account).await.map_err(WebError::from)?;
    let _ = inv.revoke_user_sessions(&id).await;
    let note = if locale.starts_with("en") {
        NotifyRequest::in_app(
            id.clone(),
            "Password reset",
            "An administrator reset your password. Sign in with the new one.",
        )
        .with_category(MessageCategory::Security)
        .with_source("forge.module.system")
    } else {
        NotifyRequest::in_app(
            id.clone(),
            "密码已重置",
            "管理员重置了你的登录密码，请使用新密码重新登录。",
        )
        .with_category(MessageCategory::Security)
        .with_source("forge.module.system")
    };
    let key = IdempotencyKey::new(format!("pwreset:{id}:{}", Uuid::new_v4()))
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    let _ = publisher.notify_user(&system_ctx(), &key, note).await;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.users",
        Some(&id),
        "reset_password",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}
