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
    state
        .optouts
        .put(
            &claims.tenant_id,
            RecipientKind::Operator,
            &claims.user_id,
            claims.channel,
            "unsubscribe",
            now,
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
