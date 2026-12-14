use super::*;

pub(super) async fn expire_orders(state: &MallHttpState) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0);
    if let Err(error) = state
        .service
        .ordering()
        .expire_pending_orders(now.saturating_sub(ORDER_PAYMENT_TTL_MS))
        .await
    {
        tracing::warn!(error = %error, "mall order expiry failed");
    }
}

pub(super) async fn list_orders(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    expire_orders(&state).await;
    let (page, size) = page_from_query(&params);
    let filter = OrderFilter {
        merchant_id: params.get("merchant_id").cloned(),
        buyer_id: params.get("buyer_id").cloned(),
        status: params.get("status").cloned(),
        checkout_no: params.get("checkout_no").cloned(),
        tenant_id: tenant_filter(&access),
        limit: Some(size as i64),
        offset: Some(((page - 1) * size) as i64),
    };
    let total = state
        .service
        .ordering()
        .count_orders(&filter)
        .await
        .map_err(map)?;
    let rows = state
        .service
        .ordering()
        .list_orders(filter)
        .await
        .map_err(map)?;
    Ok(Json(page_json_page(rows, total, page, size)))
}

pub(super) async fn get_order(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .ordering()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    Ok(Json(json!({ "data": view })))
}

pub(super) async fn pay_order(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<PayBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.order.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .ordering()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let order = state
        .service
        .ordering()
        .mark_paid(PaidOrder {
            order_id: id.clone(),
            provider: body.provider,
            channel: body.channel,
            external_no: body.external_no,
            gateway_attempt_id: None,
            amount_cents: body.amount_cents.unwrap_or(view.order.payable_cents),
            actor: Some(user.user.id.clone()),
        })
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "order.pay",
        &id,
        json!({ "amount": order.order.paid_cents }),
    )
    .await?;
    distribute_paid(&state, &order).await;
    notify_order(&state, &order, "Order paid", &order.order.order_no).await;
    Ok(Json(json!({ "data": order })))
}

pub(super) async fn ship_order(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<ShipBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.order.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .ordering()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let order = state
        .service
        .ordering()
        .ship_order(ShipOrder {
            order_id: id.clone(),
            carrier: body.carrier,
            tracking_no: body.tracking_no,
            actor: Some(user.user.id.clone()),
        })
        .await
        .map_err(map)?;
    audit(&state.audit, &user, "order.ship", &id, json!({})).await?;
    notify_order(&state, &order, "Order shipped", &order.order.order_no).await;
    Ok(Json(json!({ "data": order })))
}

pub(super) async fn deliver_order(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.order.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .ordering()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let order = state
        .service
        .ordering()
        .deliver_order(&id, &user.user.id)
        .await
        .map_err(map)?;
    audit(&state.audit, &user, "order.deliver", &id, json!({})).await?;
    notify_order(&state, &order, "Order delivered", &order.order.order_no).await;
    Ok(Json(json!({ "data": order })))
}

pub(super) async fn cancel_order(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<CancelBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.order.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .ordering()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let order = state
        .service
        .ordering()
        .cancel_order(&id, &user.user.id, body.note.as_deref())
        .await
        .map_err(map)?;
    audit(&state.audit, &user, "order.cancel", &id, json!({})).await?;
    notify_order(&state, &order, "Order cancelled", &order.order.order_no).await;
    Ok(Json(json!({ "data": order })))
}

pub(super) async fn list_shipment_events(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let order = state
        .service
        .ordering()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, order.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let events = state
        .service
        .ordering()
        .list_shipment_events(&id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": events })))
}

pub(super) async fn append_shipment_event(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<ShipmentEventBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.order.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let order = state
        .service
        .ordering()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, order.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let event = state
        .service
        .ordering()
        .append_shipment_event(
            &id,
            body.shipment_id.as_deref(),
            &body.status,
            body.description.as_deref(),
            body.occurred_at_unix_ms.unwrap_or_else(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_millis() as u64)
                    .unwrap_or(0)
            }),
        )
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "shipment.event",
        &id,
        json!({ "status": event.status }),
    )
    .await?;
    Ok(Json(json!({ "data": event })))
}

pub(super) async fn member_checkout(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<CheckoutBody>,
) -> Result<Json<Value>, WebError> {
    let orders = state
        .service
        .place_order(CheckoutRequest {
            checkout_no: body.checkout_no,
            buyer_id: principal.member_id.clone(),
            items: body.items,
            address: body.address,
            remark: body.remark,
            tenant_id: Some(principal.tenant_id.clone()),
            coupon_claim_id: body.coupon_claim_id,
            points_to_use: body.points_to_use,
            promotion: None,
        })
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": orders })))
}

pub(super) async fn member_shipment_events(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let order = state
        .service
        .ordering()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if order.order.buyer_id != principal.member_id
        || order.order.tenant_id.as_deref() != Some(principal.tenant_id.as_str())
    {
        return Err(WebError::NotFound);
    }
    let events = state
        .service
        .ordering()
        .list_shipment_events(&id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": events })))
}

pub(super) async fn member_orders(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    expire_orders(&state).await;
    let (page, size) = page_from_query(&params);
    let filter = OrderFilter {
        buyer_id: Some(principal.member_id.clone()),
        tenant_id: Some(principal.tenant_id.clone()),
        limit: Some(size as i64),
        offset: Some(((page - 1) * size) as i64),
        ..OrderFilter::default()
    };
    let total = state
        .service
        .ordering()
        .count_orders(&filter)
        .await
        .map_err(map)?;
    let rows = state
        .service
        .ordering()
        .list_orders(filter)
        .await
        .map_err(map)?;
    Ok(Json(page_json_page(rows, total, page, size)))
}

pub(super) async fn member_order(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let view = state
        .service
        .ordering()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if view.order.buyer_id != principal.member_id
        || view.order.tenant_id.as_deref() != Some(principal.tenant_id.as_str())
    {
        return Err(WebError::NotFound);
    }
    Ok(Json(json!({ "data": view })))
}

pub(super) async fn member_cancel(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let view = state
        .service
        .ordering()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if view.order.buyer_id != principal.member_id
        || view.order.tenant_id.as_deref() != Some(principal.tenant_id.as_str())
    {
        return Err(WebError::NotFound);
    }
    let order = state
        .service
        .ordering()
        .cancel_order(&id, &principal.member_id, Some("member cancel"))
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": order })))
}
