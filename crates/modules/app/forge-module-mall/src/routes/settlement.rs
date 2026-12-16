use super::*;

pub(super) async fn sales_report(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0);
    let from = params
        .get("from")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or_else(|| now.saturating_sub(30 * 86_400_000));
    let to = params
        .get("to")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(now);
    let rows = state
        .service
        .settlement()
        .sales_report(tenant_filter(&access).as_deref(), from, to)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "from": from, "to": to })))
}

pub(super) async fn list_invoices(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows = state
        .service
        .settlement()
        .list_invoices(
            tenant_filter(&access).as_deref(),
            None,
            params.get("status").map(String::as_str),
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

pub(super) async fn decide_invoice(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<DecideInvoiceBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.invoice.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let exists = state
        .service
        .settlement()
        .list_invoices(tenant_filter(&access).as_deref(), None, None)
        .await
        .map_err(map)?
        .into_iter()
        .any(|invoice| invoice.id == id);
    if !exists {
        return Err(WebError::NotFound);
    }
    let invoice = state
        .service
        .settlement()
        .decide_invoice(
            &id,
            &body.status,
            body.invoice_url.as_deref(),
            body.note.as_deref(),
        )
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "invoice.decide",
        &id,
        json!({ "status": invoice.status }),
    )
    .await?;
    Ok(Json(json!({ "data": invoice })))
}

pub(super) async fn merchant_balance(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(merchant_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let merchant = state
        .service
        .merchant()
        .get_merchant(&merchant_id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, merchant.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let tenant = tenant_filter(&access);
    let balance = state
        .service
        .settlement()
        .merchant_balance(&merchant_id, tenant.as_deref())
        .await
        .map_err(map)?;
    let ledger = state
        .service
        .settlement()
        .merchant_ledger(&merchant_id, tenant.as_deref())
        .await
        .map_err(map)?;
    Ok(Json(json!({ "balance_cents": balance, "ledger": ledger })))
}

pub(super) async fn settle_merchant(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<SettleBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.settlement.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let merchant = state
        .service
        .merchant()
        .get_merchant(&body.merchant_id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, merchant.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let settlement = state
        .service
        .settlement()
        .settle_merchant(
            &body.merchant_id,
            &body.period_start,
            &body.period_end,
            &user.user.id,
            tenant_filter(&access).as_deref(),
        )
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "settlement.create",
        &settlement.id,
        json!({ "merchant": body.merchant_id }),
    )
    .await?;
    Ok(Json(json!({ "data": settlement })))
}

pub(super) async fn list_settlements(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows = state
        .service
        .settlement()
        .list_settlements(
            params.get("merchant_id").map(String::as_str),
            tenant_filter(&access).as_deref(),
        )
        .await
        .map_err(map)?;
    let mut visible = Vec::new();
    for row in rows {
        if let Some(merchant) = state
            .service
            .merchant()
            .get_merchant(&row.merchant_id)
            .await
            .map_err(map)?
        {
            if mall_visible(&access, merchant.tenant_id.as_deref()) {
                visible.push(row);
            }
        }
    }
    Ok(Json(
        json!({ "data": visible, "total": (rows_len(&visible)) }),
    ))
}

pub(super) async fn member_request_invoice(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<InvoiceBody>,
) -> Result<Json<Value>, WebError> {
    let invoice = state
        .service
        .settlement()
        .request_invoice(
            &principal.tenant_id,
            &principal.member_id,
            &body.order_id,
            &body.kind,
            &body.title,
            body.tax_no.as_deref(),
            body.email.as_deref(),
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": invoice })))
}

pub(super) async fn member_invoices(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows = state
        .service
        .settlement()
        .list_invoices(
            Some(principal.tenant_id.as_str()),
            Some(principal.member_id.as_str()),
            None,
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows })))
}
