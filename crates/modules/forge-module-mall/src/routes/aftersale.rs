use super::*;

pub(super) async fn list_refunds(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let status = params.get("status").cloned();
    let rows = state
        .service
        .aftersale()
        .list_refunds(status.as_deref())
        .await
        .map_err(map)?;
    let mut visible = Vec::new();
    for refund in rows {
        if let Some(order) = state
            .service
            .ordering()
            .get_order(&refund.order_id)
            .await
            .map_err(map)?
        {
            if mall_visible(&access, order.order.tenant_id.as_deref()) {
                visible.push(refund);
            }
        }
    }
    let (page, size) = page_from_query(&params);
    Ok(Json(page_json(visible, page, size)))
}

pub(super) async fn create_refund(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<RefundBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.refund.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let order = state
        .service
        .ordering()
        .get_order(&body.order_id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, order.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let refund = state
        .service
        .aftersale()
        .request_refund(RefundRequest {
            order_id: body.order_id,
            order_item_id: body.order_item_id,
            amount_cents: body.amount_cents,
            quantity: body.quantity,
            reason: body.reason,
            actor: Some(user.user.id.clone()),
            buyer_id: None,
        })
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "refund.request",
        &refund.id,
        json!({ "order_id": refund.order_id, "amount": refund.amount_cents }),
    )
    .await?;
    Ok(Json(json!({ "data": refund })))
}

pub(super) async fn decide_refund(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<DecisionBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.refund.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let refunds = state
        .service
        .aftersale()
        .list_refunds(None)
        .await
        .map_err(map)?;
    let refund = refunds
        .into_iter()
        .find(|r| r.id == id)
        .ok_or(WebError::NotFound)?;
    let order = state
        .service
        .ordering()
        .get_order(&refund.order_id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, order.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    if body.approve {
        if let Some(payment) = order.payments.iter().rev().find(|payment| {
            payment
                .gateway_attempt_id
                .as_deref()
                .is_some_and(|id| !id.trim().is_empty())
        }) {
            let gateway = state.refund_gateway.as_ref().ok_or_else(|| {
                WebError::Unavailable("payment gateway refund is not configured".into())
            })?;
            let tenant = order.order.tenant_id.as_deref().ok_or_else(|| {
                WebError::BadRequest("tenant is required for gateway refund".into())
            })?;
            gateway
                .refund(
                    tenant,
                    payment.gateway_attempt_id.as_deref().unwrap_or_default(),
                    refund.amount_cents,
                    &refund.id,
                    Some(&refund.reason),
                )
                .await
                .map_err(WebError::BadGateway)?;
        }
    }
    let refund = state
        .service
        .aftersale()
        .decide_refund(RefundDecision {
            refund_id: id.clone(),
            approve: body.approve,
            operator: user.user.id.clone(),
            note: body.note,
        })
        .await
        .map_err(map)?;
    if body.approve {
        distribute_refund(&state, &refund.order_id, refund.amount_cents).await;
    }
    audit(
        &state.audit,
        &user,
        "refund.decide",
        &id,
        json!({ "approve": body.approve }),
    )
    .await?;
    Ok(Json(json!({ "data": refund })))
}

pub(super) async fn list_returns(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows = state
        .service
        .aftersale()
        .list_returns(
            tenant_filter(&access).as_deref(),
            None,
            params.get("status").map(String::as_str),
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

pub(super) async fn decide_return(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<DecideReturnBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.refund.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let ret = state
        .service
        .aftersale()
        .list_returns(tenant_filter(&access).as_deref(), None, None)
        .await
        .map_err(map)?
        .into_iter()
        .find(|ret| ret.id == id)
        .ok_or(WebError::NotFound)?;
    let mut refund_id: Option<String> = ret.refund_id.clone();
    if body.status == "inspected" && body.create_refund && refund_id.is_none() {
        let order = state
            .service
            .ordering()
            .get_order(&ret.order_id)
            .await
            .map_err(map)?
            .ok_or(WebError::NotFound)?;
        let item = order
            .items
            .iter()
            .find(|item| item.id == ret.order_item_id)
            .ok_or(WebError::NotFound)?;
        let order_gross: i64 = order
            .items
            .iter()
            .map(|row| row.total_cents.saturating_add(row.tax_cents))
            .sum();
        let item_gross = item.total_cents.saturating_add(item.tax_cents);
        let amount_cents = if order_gross > 0 {
            order
                .order
                .paid_cents
                .saturating_mul(item_gross)
                .saturating_mul(ret.quantity as i64)
                .checked_div(order_gross.saturating_mul(item.quantity.max(1) as i64))
                .unwrap_or(0)
        } else {
            0
        };
        let refund = state
            .service
            .aftersale()
            .request_refund(RefundRequest {
                order_id: ret.order_id.clone(),
                order_item_id: Some(ret.order_item_id.clone()),
                amount_cents,
                quantity: Some(ret.quantity),
                reason: ret.reason.clone(),
                actor: Some(user.user.id.clone()),
                buyer_id: None,
            })
            .await
            .map_err(map)?;
        let refund = state
            .service
            .aftersale()
            .decide_refund(RefundDecision {
                refund_id: refund.id.clone(),
                approve: true,
                operator: user.user.id.clone(),
                note: body.note.clone(),
            })
            .await
            .map_err(map)?;
        distribute_refund(&state, &refund.order_id, refund.amount_cents).await;
        refund_id = Some(refund.id);
    }
    let ret = state
        .service
        .aftersale()
        .decide_return(
            &id,
            &body.status,
            body.note.as_deref(),
            refund_id.as_deref(),
        )
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "return.decide",
        &id,
        json!({ "status": ret.status, "refund_id": ret.refund_id }),
    )
    .await?;
    Ok(Json(json!({ "data": ret })))
}

pub(super) async fn member_refund(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<MemberRefundBody>,
) -> Result<Json<Value>, WebError> {
    let order = state
        .service
        .ordering()
        .get_order(&body.order_id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if order.order.buyer_id != principal.member_id
        || order.order.tenant_id.as_deref() != Some(principal.tenant_id.as_str())
    {
        return Err(WebError::NotFound);
    }
    let refund = state
        .service
        .aftersale()
        .request_refund(RefundRequest {
            order_id: body.order_id,
            order_item_id: body.order_item_id,
            amount_cents: body.amount_cents,
            quantity: body.quantity,
            reason: body.reason,
            actor: Some(principal.member_id.clone()),
            buyer_id: Some(principal.member_id),
        })
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": refund })))
}

pub(super) async fn member_request_return(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<ReturnBody>,
) -> Result<Json<Value>, WebError> {
    let ret = state
        .service
        .aftersale()
        .request_return(
            &principal.tenant_id,
            &principal.member_id,
            &body.order_item_id,
            body.quantity,
            &body.reason,
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": ret })))
}

pub(super) async fn member_returns(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows = state
        .service
        .aftersale()
        .list_returns(
            Some(principal.tenant_id.as_str()),
            Some(principal.member_id.as_str()),
            None,
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows })))
}
