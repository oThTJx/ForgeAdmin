use super::*;

pub(super) async fn unsubscribe_get(
    State(state): State<MessagingPublicState>,
    Query(query): Query<UnsubscribeQuery>,
) -> Result<Response, WebError> {
    let Some(signer) = state.signer.as_ref() else {
        return Err(WebError::Unavailable(
            "unsubscribe is not configured".into(),
        ));
    };
    let token = query
        .token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| WebError::BadRequest("token required".into()))?;
    let claims = signer.verify(token).map_err(WebError::BadRequest)?;
    Ok(Html(unsubscribe_confirm_page(token, claims.channel.as_str())).into_response())
}

pub(super) async fn unsubscribe_post(
    State(state): State<MessagingPublicState>,
    Query(query): Query<UnsubscribeQuery>,
) -> Result<Response, WebError> {
    let Some(signer) = state.signer.as_ref() else {
        return Err(WebError::Unavailable(
            "unsubscribe is not configured".into(),
        ));
    };
    let token = query
        .token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| WebError::BadRequest("token required".into()))?;
    let claims = signer.verify(token).map_err(WebError::BadRequest)?;
    let now = unix_now();
    // A public unsubscribe carries no ambient tenant scope. Establish the
    // token's tenant explicitly so the scoped pool resolves to that tenant and
    // the opt-out row satisfies RLS instead of being denied.
    let tenant = forge_kernel::core::TenantId::new(claims.tenant_id.clone())
        .map_err(|_| WebError::BadRequest("token tenant is invalid".into()))?;
    let tenant_id = claims.tenant_id.clone();
    let user_id = claims.user_id.clone();
    let channel = claims.channel;
    let optouts = state.optouts.clone();
    forge_kernel::core::with_tenant(
        forge_kernel::core::TenantContext::Tenant(tenant),
        async move {
            optouts
                .put(
                    &tenant_id,
                    RecipientKind::Operator,
                    &user_id,
                    channel,
                    "unsubscribe",
                    now,
                )
                .await
        },
    )
    .await
    .map_err(WebError::Internal)?;
    tracing::info!(
        user_id = %claims.user_id,
        channel = %claims.channel.as_str(),
        source = "unsubscribe",
        "messaging opt-out recorded"
    );
    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        "ok",
    )
        .into_response())
}
