use async_trait::async_trait;

use super::*;

use crate::commerce::aftersale::domain as rules;

#[async_trait]
impl AftersaleStore for MemoryCommerceStore {
    async fn request_refund(&self, request: RefundRequest) -> CommerceResult<Refund> {
        if request.amount_cents <= 0 {
            return Err(CommerceError::Invalid("refund amount must be > 0".into()));
        }
        if request.reason.trim().is_empty() {
            return Err(CommerceError::Invalid("refund reason required".into()));
        }
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let order = state
            .orders
            .get(&request.order_id)
            .ok_or(CommerceError::NotFound)?;
        if order.order.payment_status == "unpaid" {
            return Err(CommerceError::Conflict("order is unpaid".into()));
        }
        if request.amount_cents
            > rules::remaining_refundable(order.order.paid_cents, order.order.refunded_cents)
        {
            return Err(CommerceError::Invalid(
                "refund exceeds remaining paid amount".into(),
            ));
        }
        if let Some(item_id) = &request.order_item_id {
            let item = order
                .items
                .iter()
                .find(|i| i.id == *item_id)
                .ok_or_else(|| CommerceError::Invalid("unknown order item".into()))?;
            let remaining_qty = rules::refundable_quantity(item.quantity, item.refunded_quantity);
            let quantity = request.quantity.ok_or_else(|| {
                CommerceError::Invalid("refund quantity required for item refunds".into())
            })?;
            if quantity <= 0 || quantity > remaining_qty {
                return Err(CommerceError::Invalid("invalid refund quantity".into()));
            }
            let remaining_amount = rules::item_refund_cap_cents(
                item.total_cents,
                item.tax_cents,
                item.quantity,
                quantity,
            );
            if request.amount_cents > remaining_amount {
                return Err(CommerceError::Invalid("refund exceeds item amount".into()));
            }
        }
        let refund = Refund {
            id: id("rfd"),
            order_id: request.order_id.clone(),
            order_item_id: request.order_item_id.clone(),
            amount_cents: request.amount_cents,
            currency: order.order.currency.clone(),
            quantity: request.quantity,
            reason: request.reason.trim().to_string(),
            status: "pending".into(),
            operator: request.actor.clone(),
            note: None,
            created_at_unix_ms: now_ms(),
            decided_at_unix_ms: None,
        };
        state.refunds.insert(refund.id.clone(), refund.clone());
        if let Some(order) = state.orders.get_mut(&request.order_id) {
            order.refunds.push(refund.clone());
            add_event(
                order,
                "refund_requested",
                None,
                None,
                request.actor.as_deref(),
                Some(&refund.reason),
            );
        }
        Ok(refund)
    }
    async fn decide_refund(&self, decision: RefundDecision) -> CommerceResult<Refund> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let mut refund = state
            .refunds
            .get(&decision.refund_id)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        if refund.status != "pending" {
            return Err(CommerceError::Conflict("refund is already decided".into()));
        }
        if decision.approve {
            let order = state
                .orders
                .get(&refund.order_id)
                .ok_or(CommerceError::NotFound)?;
            if order.order.payment_status == "unpaid" {
                return Err(CommerceError::Conflict("order is unpaid".into()));
            }
            if refund.amount_cents
                > rules::remaining_refundable(order.order.paid_cents, order.order.refunded_cents)
            {
                return Err(CommerceError::Conflict(
                    "refund exceeds remaining paid amount".into(),
                ));
            }
            if let Some(item_id) = &refund.order_item_id {
                let remaining = order
                    .items
                    .iter()
                    .find(|item| item.id == *item_id)
                    .map(|item| rules::refundable_quantity(item.quantity, item.refunded_quantity))
                    .unwrap_or(0);
                let quantity = refund.quantity.ok_or_else(|| {
                    CommerceError::Invalid("refund quantity required for item refunds".into())
                })?;
                if quantity <= 0 || quantity > remaining {
                    return Err(CommerceError::Invalid(
                        "refund quantity exceeds remaining".into(),
                    ));
                }
            }
        }
        let now = now_ms();
        refund.status = if decision.approve {
            "completed"
        } else {
            "rejected"
        }
        .into();
        refund.operator = Some(decision.operator.clone());
        refund.note = decision.note.clone();
        refund.decided_at_unix_ms = Some(now);
        state.refunds.insert(refund.id.clone(), refund.clone());

        let order_id = refund.order_id.clone();
        if let Some(order) = state.orders.get_mut(&order_id) {
            if let Some(snapshot) = order.refunds.iter_mut().find(|row| row.id == refund.id) {
                *snapshot = refund.clone();
            }
        }
        if decision.approve {
            let shipped = state
                .orders
                .get(&order_id)
                .map(|o| o.order.status == "shipped" || o.order.status == "completed")
                .unwrap_or(false);
            let quantity = refund.quantity.unwrap_or(0);
            if let Some(item_id) = &refund.order_item_id {
                let sku_id = state
                    .orders
                    .get(&order_id)
                    .and_then(|o| o.items.iter().find(|i| i.id == *item_id))
                    .map(|i| i.sku_id.clone())
                    .unwrap_or_default();
                if quantity > 0 && !sku_id.is_empty() {
                    let mut released = 0i64;
                    for view in state.products.values_mut() {
                        if let Some(sku) = view.skus.iter_mut().find(|s| s.id == sku_id) {
                            let take = quantity as i64;
                            if !shipped {
                                let release = take.min(sku.reserved);
                                sku.reserved -= release;
                                released = release;
                            }
                            sku.stock += take;
                            sku.version += 1;
                        }
                    }
                    state.inventory.push(InventoryLedger {
                        id: id("inv"),
                        sku_id,
                        order_id: Some(order_id.clone()),
                        delta_stock: quantity as i64,
                        delta_reserved: -released,
                        reason: "refund_restock".into(),
                        actor: Some(decision.operator.clone()),
                        created_at_unix_ms: now,
                    });
                }
                if let Some(order) = state.orders.get_mut(&order_id) {
                    if let Some(item) = order.items.iter_mut().find(|i| i.id == *item_id) {
                        item.refunded_quantity =
                            (item.refunded_quantity + quantity).min(item.quantity);
                    }
                }
            } else if state.orders.get(&order_id).is_some_and(|order| {
                refund.amount_cents >= order.order.paid_cents - order.order.refunded_cents
            }) {
                let items = state
                    .orders
                    .get(&order_id)
                    .map(|order| order.items.clone())
                    .unwrap_or_default();
                for item in items {
                    let remaining = item.quantity - item.refunded_quantity;
                    if remaining <= 0 {
                        continue;
                    }
                    let take = remaining as i64;
                    let mut released = 0i64;
                    for view in state.products.values_mut() {
                        if let Some(sku) = view.skus.iter_mut().find(|s| s.id == item.sku_id) {
                            if !shipped {
                                let release = take.min(sku.reserved);
                                sku.reserved -= release;
                                released = release;
                            }
                            sku.stock += take;
                            sku.version += 1;
                        }
                    }
                    state.inventory.push(InventoryLedger {
                        id: id("inv"),
                        sku_id: item.sku_id.clone(),
                        order_id: Some(order_id.clone()),
                        delta_stock: take,
                        delta_reserved: -released,
                        reason: "refund_restock".into(),
                        actor: Some(decision.operator.clone()),
                        created_at_unix_ms: now,
                    });
                }
                if let Some(order) = state.orders.get_mut(&order_id) {
                    for item in &mut order.items {
                        item.refunded_quantity = item.quantity;
                    }
                }
            }

            let (merchant_id, tenant_id, paid, prev_refunded) = state
                .orders
                .get(&order_id)
                .map(|o| {
                    (
                        o.order.merchant_id.clone(),
                        o.order.tenant_id.clone(),
                        o.order.paid_cents,
                        o.order.refunded_cents,
                    )
                })
                .ok_or(CommerceError::NotFound)?;
            let remaining_commission: i64 = -state
                .ledger
                .iter()
                .filter(|entry| {
                    entry.merchant_id == merchant_id
                        && entry.order_id.as_deref() == Some(order_id.as_str())
                        && matches!(entry.kind.as_str(), "commission" | "commission_refund")
                })
                .map(|entry| entry.amount_cents)
                .sum::<i64>();
            ledger_credit(
                &mut state,
                &merchant_id,
                tenant_id.as_deref(),
                &order_id,
                "refund",
                -refund.amount_cents,
            );
            let remaining_paid = paid - prev_refunded;
            let commission_back = rules::commission_reversal(
                remaining_commission,
                refund.amount_cents,
                remaining_paid,
            );
            if commission_back > 0 {
                ledger_credit(
                    &mut state,
                    &merchant_id,
                    tenant_id.as_deref(),
                    &order_id,
                    "commission_refund",
                    commission_back,
                );
            }
            if let Some(order) = state.orders.get_mut(&order_id) {
                order.order.refunded_cents = prev_refunded + refund.amount_cents;
                order.order.version += 1;
                order.order.payment_status =
                    rules::payment_status_after_refund(paid, order.order.refunded_cents).into();
                let all_refunded = order
                    .items
                    .iter()
                    .all(|i| i.refunded_quantity >= i.quantity);
                if rules::cancel_order_after_refund(shipped, all_refunded)
                    && order.order.status != "cancelled"
                {
                    order.order.status = "cancelled".into();
                    order.order.cancelled_at_unix_ms = Some(now);
                }
                let status_after = order.order.status.clone();
                add_event(
                    order,
                    "refund_completed",
                    None,
                    Some(status_after.as_str()),
                    Some(decision.operator.as_str()),
                    decision.note.as_deref(),
                );
            }
            let view = state
                .orders
                .get(&order_id)
                .cloned()
                .ok_or(CommerceError::NotFound)?;
            let tenant = crate::outbox::tenant_scope(view.order.tenant_id.as_deref())?;
            let refund_lines = refund
                .order_item_id
                .as_ref()
                .and_then(|item_id| {
                    view.items
                        .iter()
                        .find(|item| &item.id == item_id)
                        .map(|item| forge_module_mall_api::OrderRefundLineV1 {
                            product_id: item.product_id.clone(),
                            sku_id: item.sku_id.clone(),
                            refund_cents: refund.amount_cents,
                        })
                })
                .into_iter()
                .collect();
            let payload = forge_module_mall_api::OrderRefundedV1::new(
                view.order.id.clone(),
                view.order.buyer_id.clone(),
                refund.amount_cents,
                view.order.currency.clone(),
                refund_lines,
            );
            let event = forge_contracts::events::EventEnvelope::new(
                tenant,
                forge_module_mall_api::EVENT_ORDER_REFUNDED_V1,
                serde_json::to_value(payload).map_err(|e| CommerceError::Storage(e.to_string()))?,
            )
            .version(1);
            state.outbox.push(event);
        } else if let Some(order) = state.orders.get_mut(&order_id) {
            add_event(
                order,
                "refund_rejected",
                None,
                None,
                Some(decision.operator.as_str()),
                decision.note.as_deref(),
            );
        }
        Ok(refund)
    }
    async fn list_refunds(&self, status: Option<&str>) -> CommerceResult<Vec<Refund>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut out: Vec<Refund> = state
            .refunds
            .values()
            .filter(|r| status.map(|s| r.status == s).unwrap_or(true))
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.created_at_unix_ms));
        Ok(out)
    }
    async fn request_return(
        &self,
        tenant_id: &str,
        member_id: &str,
        order_item_id: &str,
        quantity: i32,
        reason: &str,
    ) -> CommerceResult<ReturnRequest> {
        if quantity <= 0 || reason.trim().is_empty() {
            return Err(CommerceError::Invalid("invalid return request".into()));
        }
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let (order_id, product_qty) = state
            .orders
            .values()
            .find_map(|order| {
                order
                    .items
                    .iter()
                    .find(|item| item.id == order_item_id)
                    .map(|item| (order.order.id.clone(), item.quantity))
            })
            .ok_or(CommerceError::NotFound)?;
        let order = state.orders.get(&order_id).ok_or(CommerceError::NotFound)?;
        if order.order.tenant_id.as_deref() != Some(tenant_id) || order.order.buyer_id != member_id
        {
            return Err(CommerceError::NotFound);
        }
        if !rules::returns_require_paid_order(&order.order.status) {
            return Err(CommerceError::Conflict(
                "returns require a paid order".into(),
            ));
        }
        let reserved: i32 = state
            .returns
            .values()
            .filter(|ret| ret.order_item_id == order_item_id && ret.status != "rejected")
            .map(|ret| ret.quantity)
            .sum();
        if rules::return_quantity_remaining(product_qty, reserved as i64) < quantity as i64 {
            return Err(CommerceError::Conflict(
                "return quantity exceeds remaining".into(),
            ));
        }
        let now = now_ms();
        let ret = ReturnRequest {
            id: id("ret"),
            order_id,
            order_item_id: order_item_id.to_string(),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            quantity,
            reason: reason.trim().to_string(),
            status: "requested".into(),
            inspection_note: None,
            refund_id: None,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
        };
        state.returns.insert(ret.id.clone(), ret.clone());
        Ok(ret)
    }
    async fn list_returns(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
        status: Option<&str>,
    ) -> CommerceResult<Vec<ReturnRequest>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<ReturnRequest> = state
            .returns
            .values()
            .filter(|ret| {
                tenant_id
                    .map(|tenant| ret.tenant_id == tenant)
                    .unwrap_or(true)
            })
            .filter(|ret| {
                member_id
                    .map(|member| ret.member_id == member)
                    .unwrap_or(true)
            })
            .filter(|ret| status.map(|status| ret.status == status).unwrap_or(true))
            .cloned()
            .collect();
        rows.sort_by_key(|ret| std::cmp::Reverse(ret.created_at_unix_ms));
        Ok(rows)
    }
    async fn decide_return(
        &self,
        return_id: &str,
        status: &str,
        note: Option<&str>,
        refund_id: Option<&str>,
    ) -> CommerceResult<ReturnRequest> {
        if !matches!(status, "approved" | "rejected" | "received" | "inspected") {
            return Err(CommerceError::Invalid("invalid return status".into()));
        }
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let ret = state
            .returns
            .get_mut(return_id)
            .ok_or(CommerceError::NotFound)?;
        if !rules::valid_return_transition(&ret.status, status) {
            return Err(CommerceError::Conflict(
                "invalid return status transition".into(),
            ));
        }
        ret.status = status.to_string();
        if let Some(note) = note {
            ret.inspection_note = Some(note.trim().to_string());
        }
        if let Some(refund_id) = refund_id {
            ret.refund_id = Some(refund_id.to_string());
        }
        ret.updated_at_unix_ms = now_ms();
        Ok(ret.clone())
    }
}
