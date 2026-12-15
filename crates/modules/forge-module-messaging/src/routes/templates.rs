use super::*;

/// Test/helper: notify a single user (requires campaign.send for now).
pub(super) async fn notify_user(
    user: CurrentUser,
    headers: HeaderMap,
    State(MessagingTenantScoped(tenant_scoped)): State<MessagingTenantScoped>,
    State(publisher): State<SharedPublisher>,
    Json(input): Json<NotifyRequest>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.campaign.send")?;
    let key = match client_idempotency_key(&headers, None) {
        Ok(k) => k,
        Err(_) => IdempotencyKey::new(format!("notify:{}:{}", input.user_id, Uuid::new_v4()))
            .map_err(|e| WebError::BadRequest(e.to_string()))?,
    };
    let id = publisher
        .notify_user(&user_ctx(&user, tenant_scoped)?, &key, input)
        .await
        .map_err(map_api)?;
    Ok(Json(json!({ "data": { "id": id } })))
}

pub(super) async fn preview_template(
    user: CurrentUser,
    State(store): State<Arc<dyn TemplateStore>>,
    Path(id): Path<String>,
    Json(body): Json<TemplatePreviewIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.template.read")?;
    let template = store
        .get_by_id(&id, &recipient_tenant(&user)?)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    validate_template(&template).map_err(map_api)?;
    let rendered = render_template(&template, &body.variables).map_err(map_api)?;
    Ok(Json(json!({
        "subject": rendered.subject,
        "text": rendered.text,
        "html": rendered.html,
        "sms_mapping": rendered.sms_mapping,
    })))
}

pub(super) async fn test_send_template(
    user: CurrentUser,
    State(store): State<Arc<dyn TemplateStore>>,
    State(email): State<Arc<dyn EmailTransport>>,
    State(limiter): State<Arc<TestSendLimiter>>,
    State(allowlist): State<Arc<[String]>>,
    State(audit): State<SharedAudit>,
    Path(id): Path<String>,
    Json(body): Json<TemplateTestSendIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "messaging.template.test_send")?;
    let destination = destination_allowed_for_test_send(&user, &body.destination, &allowlist)?;
    let template = store
        .get_by_id(&id, &recipient_tenant(&user)?)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    validate_template(&template).map_err(map_api)?;
    if template.channel != Channel::Email {
        return Err(WebError::BadRequest(
            "test-send currently supports email templates only".into(),
        ));
    }
    limiter.check(&user.user.id, unix_now())?;
    let rendered = render_template(&template, &body.variables).map_err(map_api)?;
    let subject = format!(
        "[TEST] {}",
        rendered
            .subject
            .unwrap_or_else(|| template.template_key.clone())
    );
    email
        .send(&EmailMessage {
            to: destination,
            subject,
            text: rendered.text,
            html: rendered.html,
            reply_to: None,
            list_unsubscribe: None,
            auto_submitted: true,
            message_id: None,
        })
        .await
        .map_err(|e| WebError::BadGateway(e.to_string()))?;
    audit
        .append(AuditEntry::new(
            Some(user.user.id.clone()),
            "messaging.templates",
            Some(id.clone()),
            "test_send",
            None,
            Some(json!({ "destination_masked": true })),
        ))
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true })))
}
