use super::*;

pub(super) async fn member_cart(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let items = state
        .service
        .cart()
        .list_cart(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": items })))
}

pub(super) async fn member_cart_add(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<CartItemBody>,
) -> Result<Json<Value>, WebError> {
    let item = state
        .service
        .cart()
        .upsert_cart_item(
            &principal.tenant_id,
            &principal.member_id,
            &body.sku_id,
            body.quantity,
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": item })))
}

pub(super) async fn member_cart_select(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(sku_id): Path<String>,
    Json(body): Json<CartSelectBody>,
) -> Result<Json<Value>, WebError> {
    state
        .service
        .cart()
        .set_cart_selected(
            &principal.tenant_id,
            &principal.member_id,
            &sku_id,
            body.selected,
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn member_cart_remove(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(sku_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    state
        .service
        .cart()
        .remove_cart_item(&principal.tenant_id, &principal.member_id, &sku_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn member_checkout_cart(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<CartCheckoutBody>,
) -> Result<Json<Value>, WebError> {
    let items = state
        .service
        .cart()
        .list_cart(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    let lines: Vec<CheckoutLine> = items
        .into_iter()
        .filter(|item| item.selected)
        .map(|item| CheckoutLine {
            sku_id: item.sku_id,
            quantity: item.quantity,
        })
        .collect();
    if lines.is_empty() {
        return Err(WebError::BadRequest("cart has no selected items".into()));
    }
    let orders = state
        .service
        .place_order(CheckoutRequest {
            checkout_no: body.checkout_no,
            buyer_id: principal.member_id.clone(),
            items: lines,
            address: body.address,
            remark: body.remark,
            tenant_id: Some(principal.tenant_id.clone()),
            coupon_claim_id: body.coupon_claim_id,
            points_to_use: body.points_to_use,
            promotion: None,
        })
        .await
        .map_err(map)?;
    for order in &orders {
        notify_order(&state, order, "Order created", &order.order.order_no).await;
    }
    state
        .service
        .cart()
        .clear_selected_cart(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": orders })))
}
