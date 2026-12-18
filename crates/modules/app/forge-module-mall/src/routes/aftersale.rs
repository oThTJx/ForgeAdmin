use super::*;

use crate::commerce::aftersale::domain as refund_rules;

/// Pre-flight gate that must pass before any money moves.
///
/// The adapters re-validate this atomically inside `decide_refund`; running it
/// here first means a refund that can no longer be honoured (already decided,
/// order unpaid, amount or quantity over the remaining refundable money) is
/// rejected instead of being sent to the gateway and then refused, which would
/// strand moved money on a `pending` row.
fn ensure_refund_executable(order: &OrderView, refund: &Refund) -> Result<(), WebError> {
    if refund.status != "pending" {
        return Err(WebError::Conflict("refund is already decided".into()));
    }
    if order.order.payment_status == "unpaid" {
        return Err(WebError::Conflict("order is unpaid".into()));
    }
    if refund.amount_cents
        > refund_rules::remaining_refundable(order.order.paid_cents, order.order.refunded_cents)
    {
        return Err(WebError::Conflict(
            "refund exceeds remaining paid amount".into(),
        ));
    }
    let Some(item_id) = refund.order_item_id.as_deref() else {
        return Ok(());
    };
    let item = order
        .items
        .iter()
        .find(|item| item.id == item_id)
        .ok_or(WebError::NotFound)?;
    let quantity = refund
        .quantity
        .ok_or_else(|| WebError::BadRequest("refund quantity required for item refunds".into()))?;
    if quantity <= 0
        || quantity > refund_rules::refundable_quantity(item.quantity, item.refunded_quantity)
    {
        return Err(WebError::Conflict(
            "refund quantity exceeds remaining".into(),
        ));
    }
    Ok(())
}

/// Moves the refund through the payment gateway.
///
/// The refund row is already durable in `pending` and is only flipped to
/// `completed` after the gateway accepts, so a gateway failure leaves a
/// retryable `pending` row and never a local state that claims the money moved.
/// The call is keyed by the refund id, so retrying after a failed local write
/// cannot refund twice.
async fn refund_via_gateway(
    state: &MallHttpState,
    order: &OrderView,
    refund: &Refund,
) -> Result<(), WebError> {
    let tenant = order
        .order
        .tenant_id
        .as_deref()
        .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
    let gateway = state
        .refund_gateway
        .as_ref()
        .ok_or_else(|| WebError::Unavailable("payment gateway refund is not configured".into()))?;
    let attempt_id = order
        .payments
        .iter()
        .rev()
        .filter_map(|payment| payment.gateway_attempt_id.as_deref())
        .map(str::trim)
        .find(|attempt_id| !attempt_id.is_empty())
        .ok_or_else(|| {
            WebError::Conflict("refund requires an order payment with a gateway attempt".into())
        })?;
    gateway
        .refund(
            tenant,
            attempt_id,
            refund.amount_cents,
            &refund.id,
            Some(&refund.reason),
        )
        .await
        .map_err(WebError::BadGateway)
}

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
        // The refund row is already durable in `pending`. Only a still
        // executable refund reaches the gateway, and the local decision is
        // persisted after the gateway accepts.
        ensure_refund_executable(&order, &refund)?;
        refund_via_gateway(&state, &order, &refund).await?;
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
        // The auto-refund of an inspected return follows the same protocol as a
        // manual approval: gateway first (on the durable `pending` row), local
        // completion last.
        ensure_refund_executable(&order, &refund)?;
        refund_via_gateway(&state, &order, &refund).await?;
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
