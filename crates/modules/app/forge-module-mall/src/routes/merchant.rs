use super::*;

pub(super) async fn list_merchants(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<Merchant> = state
        .service
        .list_merchants_for_mode()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|m| mall_visible(&access, m.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({
        "data": rows,
        "total": (rows_len(&rows)),
        "mode": state.service.mode(),
        "default_merchant": state.service.default_merchant(),
    })))
}

pub(super) async fn upsert_merchant(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<MerchantBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.merchant.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.unwrap_or_default();
    let mut existing_tenant: Option<String> = None;
    if !id.is_empty() {
        if let Some(existing) = state
            .service
            .merchant()
            .get_merchant(&id)
            .await
            .map_err(map)?
        {
            if !mall_visible(&access, existing.tenant_id.as_deref()) {
                return Err(WebError::NotFound);
            }
            existing_tenant = existing.tenant_id;
        }
    }
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let merchant = Merchant {
        id,
        name: body.name,
        status: body.status,
        contact_name: body.contact_name,
        contact_phone: body.contact_phone,
        commission_bps: body.commission_bps,
        currency: body.currency,
        tenant_id,
        created_at_unix_ms: 0,
        updated_at_unix_ms: 0,
    };
    let saved = state.service.upsert_merchant(merchant).await.map_err(map)?;
    audit(
        &state.audit,
        &user,
        "merchant.write",
        &saved.id,
        json!({ "after": saved }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}
