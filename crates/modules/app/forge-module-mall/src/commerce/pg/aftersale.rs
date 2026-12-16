use async_trait::async_trait;
use sqlx::Row;

use super::*;

use crate::commerce::aftersale::domain as rules;

#[async_trait]
impl AftersaleStore for PgCommerceStore {
    async fn request_refund(&self, request: RefundRequest) -> CommerceResult<Refund> {
        if request.amount_cents <= 0 {
            return Err(CommerceError::Invalid("refund amount must be > 0".into()));
        }
        if request.reason.trim().is_empty() {
            return Err(CommerceError::Invalid("refund reason required".into()));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_order WHERE id=$1 FOR UPDATE")
            .bind(&request.order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let order = order_from(&row);
        if order.payment_status == "unpaid" {
            return Err(CommerceError::Conflict("order is unpaid".into()));
        }
        if request.amount_cents
            > rules::remaining_refundable(order.paid_cents, order.refunded_cents)
        {
            return Err(CommerceError::Invalid(
                "refund exceeds remaining paid amount".into(),
            ));
        }
        if let Some(item_id) = &request.order_item_id {
            let item = sqlx::query("SELECT * FROM mall_order_item WHERE id=$1 AND order_id=$2")
                .bind(item_id)
                .bind(&order.id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .ok_or_else(|| CommerceError::Invalid("unknown order item".into()))?;
            let item = item_from(&item);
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
            order_id: order.id.clone(),
            order_item_id: request.order_item_id.clone(),
            amount_cents: request.amount_cents,
            currency: order.currency.clone(),
            quantity: request.quantity,
            reason: request.reason.trim().to_string(),
            status: "pending".into(),
            operator: request.actor.clone(),
            note: None,
            created_at_unix_ms: now_ms() as u64,
            decided_at_unix_ms: None,
        };
        sqlx::query(
            "INSERT INTO mall_refund
             (id,order_id,order_item_id,amount_cents,currency,quantity,reason,status,operator,note,created_at_unix_ms,decided_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,'pending',$8,NULL,$9,NULL)",
        )
        .bind(&refund.id)
        .bind(&refund.order_id)
        .bind(&refund.order_item_id)
        .bind(refund.amount_cents)
        .bind(&refund.currency)
        .bind(refund.quantity)
        .bind(&refund.reason)
        .bind(&refund.operator)
        .bind(refund.created_at_unix_ms as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        insert_event(
            &mut tx,
            &order.id,
            "refund_requested",
            None,
            None,
            request.actor.as_deref(),
            Some(&refund.reason),
        )
        .await?;
        tx.commit().await.map_err(map_err)?;
        Ok(refund)
    }
    async fn decide_refund(&self, decision: RefundDecision) -> CommerceResult<Refund> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_refund WHERE id=$1 FOR UPDATE")
            .bind(&decision.refund_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let mut refund = refund_from(&row);
        if refund.status != "pending" {
            return Err(CommerceError::Conflict("refund is already decided".into()));
        }
        let order_row = sqlx::query("SELECT * FROM mall_order WHERE id=$1 FOR UPDATE")
            .bind(&refund.order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let order = order_from(&order_row);
        let now = now_ms();
        refund.status = if decision.approve {
            "completed"
        } else {
            "rejected"
        }
        .into();
        refund.operator = Some(decision.operator.clone());
        refund.note = decision.note.clone();
        refund.decided_at_unix_ms = Some(now as u64);
        sqlx::query(
            "UPDATE mall_refund SET status=$2, operator=$3, note=$4, decided_at_unix_ms=$5
             WHERE id=$1",
        )
        .bind(&refund.id)
        .bind(&refund.status)
        .bind(&refund.operator)
        .bind(&refund.note)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;

        if decision.approve {
            if order.payment_status == "unpaid" {
                return Err(CommerceError::Conflict("order is unpaid".into()));
            }
            if refund.amount_cents
                > rules::remaining_refundable(order.paid_cents, order.refunded_cents)
            {
                return Err(CommerceError::Conflict(
                    "refund exceeds remaining paid amount".into(),
                ));
            }
            let shipped = order.status == "shipped" || order.status == "completed";
            if let Some(item_id) = &refund.order_item_id {
                let item_row = sqlx::query("SELECT * FROM mall_order_item WHERE id=$1")
                    .bind(item_id)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(map_err)?;
                let item = item_from(&item_row);
                let remaining = rules::refundable_quantity(item.quantity, item.refunded_quantity);
                let quantity = refund.quantity.ok_or_else(|| {
                    CommerceError::Invalid("refund quantity required for item refunds".into())
                })?;
                if quantity <= 0 || quantity > remaining {
                    return Err(CommerceError::Invalid(
                        "refund quantity exceeds remaining".into(),
                    ));
                }
                let take = quantity as i64;
                let released = if shipped {
                    0i64
                } else {
                    sqlx::query("UPDATE mall_sku SET reserved=GREATEST(reserved-$1,0) WHERE id=$2")
                        .bind(take)
                        .bind(&item.sku_id)
                        .execute(&mut *tx)
                        .await
                        .map_err(map_err)?;
                    take
                };
                sqlx::query("UPDATE mall_sku SET stock=stock+$1, version=version+1 WHERE id=$2")
                    .bind(take)
                    .bind(&item.sku_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(map_err)?;
                sqlx::query(
                    "INSERT INTO mall_inventory_ledger
                     (id,sku_id,order_id,delta_stock,delta_reserved,reason,actor,created_at_unix_ms)
                     VALUES ($1,$2,$3,$4,$5,'refund_restock',$6,$7)",
                )
                .bind(id("inv"))
                .bind(&item.sku_id)
                .bind(&order.id)
                .bind(take)
                .bind(-released)
                .bind(&decision.operator)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
                sqlx::query(
                    "UPDATE mall_order_item SET refunded_quantity = refunded_quantity + $2
                     WHERE id=$1",
                )
                .bind(item_id)
                .bind(quantity)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            } else if refund.amount_cents >= order.paid_cents - order.refunded_cents {
                let items = sqlx::query(
                    "SELECT id, sku_id, quantity, refunded_quantity FROM mall_order_item
                     WHERE order_id=$1",
                )
                .bind(&order.id)
                .fetch_all(&mut *tx)
                .await
                .map_err(map_err)?;
                for item in items {
                    let width = item.get::<i32, _>("quantity");
                    let done = item.get::<i32, _>("refunded_quantity");
                    let remaining = width - done;
                    if remaining <= 0 {
                        continue;
                    }
                    let sku_id: String = item.get("sku_id");
                    let take = remaining as i64;
                    if !shipped {
                        sqlx::query(
                            "UPDATE mall_sku SET reserved=GREATEST(reserved-$1,0) WHERE id=$2",
                        )
                        .bind(take)
                        .bind(&sku_id)
                        .execute(&mut *tx)
                        .await
                        .map_err(map_err)?;
                    }
                    sqlx::query(
                        "UPDATE mall_sku SET stock=stock+$1, version=version+1 WHERE id=$2",
                    )
                    .bind(take)
                    .bind(&sku_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(map_err)?;
                    sqlx::query(
                        "INSERT INTO mall_inventory_ledger
                         (id,sku_id,order_id,delta_stock,delta_reserved,reason,actor,created_at_unix_ms)
                         VALUES ($1,$2,$3,$4,$5,'refund_restock',$6,$7)",
                    )
                    .bind(id("inv"))
                    .bind(&sku_id)
                    .bind(&order.id)
                    .bind(take)
                    .bind(if shipped { 0 } else { -take })
                    .bind(&decision.operator)
                    .bind(now)
                    .execute(&mut *tx)
                    .await
                    .map_err(map_err)?;
                    sqlx::query(
                        "UPDATE mall_order_item SET refunded_quantity=quantity WHERE id=$1",
                    )
                    .bind(item.get::<String, _>("id"))
                    .execute(&mut *tx)
                    .await
                    .map_err(map_err)?;
                }
            }
            let remaining_commission: i64 = sqlx::query(
                "SELECT COALESCE(-SUM(amount_cents),0)
                 FROM mall_merchant_ledger
                 WHERE merchant_id=$1 AND order_id=$2
                   AND kind IN ('commission','commission_refund')",
            )
            .bind(&order.merchant_id)
            .bind(&order.id)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_err)?
            .get(0);
            insert_ledger(
                &mut tx,
                &order.merchant_id,
                order.tenant_id.as_deref(),
                &order.id,
                "refund",
                -refund.amount_cents,
                now,
            )
            .await?;
            let remaining_paid = order.paid_cents - order.refunded_cents;
            let commission_back = rules::commission_reversal(
                remaining_commission,
                refund.amount_cents,
                remaining_paid,
            );
            if commission_back > 0 {
                insert_ledger(
                    &mut tx,
                    &order.merchant_id,
                    order.tenant_id.as_deref(),
                    &order.id,
                    "commission_refund",
                    commission_back,
                    now,
                )
                .await?;
            }
            let refunded = order.refunded_cents + refund.amount_cents;
            let payment_status = rules::payment_status_after_refund(order.paid_cents, refunded);
            sqlx::query(
                "UPDATE mall_order SET refunded_cents=$2, payment_status=$3, version=version+1
                 WHERE id=$1",
            )
            .bind(&order.id)
            .bind(refunded)
            .bind(payment_status)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            let all_refunded: bool = if shipped {
                false
            } else {
                sqlx::query(
                    "SELECT COALESCE(bool_and(refunded_quantity >= quantity), TRUE) FROM mall_order_item WHERE order_id=$1",
                )
                .bind(&order.id)
                .fetch_one(&mut *tx)
                .await
                .map_err(map_err)?
                .get(0)
            };
            if rules::cancel_order_after_refund(shipped, all_refunded) {
                sqlx::query(
                    "UPDATE mall_order SET status='cancelled', cancelled_at_unix_ms=$2, version=version+1
                     WHERE id=$1 AND status <> 'cancelled'",
                )
                .bind(&order.id)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            }
            insert_event(
                &mut tx,
                &order.id,
                "refund_completed",
                None,
                None,
                Some(&decision.operator),
                decision.note.as_deref(),
            )
            .await?;
            let tenant = crate::outbox::tenant_scope(order.tenant_id.as_deref())?;
            let mut refund_lines = Vec::new();
            if let Some(item_id) = refund.order_item_id.as_deref() {
                if let Some(item_row) =
                    sqlx::query("SELECT product_id, sku_id FROM mall_order_item WHERE id=$1")
                        .bind(item_id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(map_err)?
                {
                    refund_lines.push(forge_module_mall_api::OrderRefundLineV1 {
                        product_id: item_row.get("product_id"),
                        sku_id: item_row.get("sku_id"),
                        refund_cents: refund.amount_cents,
                    });
                }
            }
            let payload = forge_module_mall_api::OrderRefundedV1::new(
                order.id.clone(),
                order.buyer_id.clone(),
                refund.amount_cents,
                refund.currency.clone(),
                refund_lines,
            );
            let event = forge_contracts::events::EventEnvelope::new(
                tenant,
                forge_module_mall_api::EVENT_ORDER_REFUNDED_V1,
                serde_json::to_value(payload).map_err(|e| CommerceError::Storage(e.to_string()))?,
            )
            .version(1);
            crate::outbox::append_event(&mut tx, &event).await?;
        } else {
            insert_event(
                &mut tx,
                &order.id,
                "refund_rejected",
                None,
                None,
                Some(&decision.operator),
                decision.note.as_deref(),
            )
            .await?;
        }
        tx.commit().await.map_err(map_err)?;
        Ok(refund)
    }
    async fn list_refunds(&self, status: Option<&str>) -> CommerceResult<Vec<Refund>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_refund
             WHERE ($1::text IS NULL OR status=$1)
             ORDER BY created_at_unix_ms DESC",
        )
        .bind(status)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(refund_from).collect())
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
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query(
            "SELECT oi.quantity AS item_quantity, oi.refunded_quantity,
                    o.id AS order_id, o.status, o.buyer_id, o.tenant_id
             FROM mall_order_item oi JOIN mall_order o ON o.id = oi.order_id
             WHERE oi.id=$1
             FOR UPDATE OF o, oi",
        )
        .bind(order_item_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        let order_tenant: Option<String> = row.get("tenant_id");
        let buyer_id: String = row.get("buyer_id");
        let status: String = row.get("status");
        if order_tenant.as_deref() != Some(tenant_id) || buyer_id != member_id {
            return Err(CommerceError::NotFound);
        }
        if !rules::returns_require_paid_order(&status) {
            return Err(CommerceError::Conflict(
                "returns require a paid order".into(),
            ));
        }
        let ordered: i32 = row.get("item_quantity");
        let reserved: i64 = sqlx::query(
            "SELECT COALESCE(SUM(quantity),0)::bigint FROM mall_return_request
             WHERE order_item_id=$1 AND status <> 'rejected'",
        )
        .bind(order_item_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_err)?
        .get(0);
        if rules::return_quantity_remaining(ordered, reserved) < quantity as i64 {
            return Err(CommerceError::Conflict(
                "return quantity exceeds remaining".into(),
            ));
        }
        let now = now_ms();
        let ret = ReturnRequest {
            id: id("ret"),
            order_id: row.get("order_id"),
            order_item_id: order_item_id.to_string(),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            quantity,
            reason: reason.trim().to_string(),
            status: "requested".into(),
            inspection_note: None,
            refund_id: None,
            created_at_unix_ms: now as u64,
            updated_at_unix_ms: now as u64,
        };
        sqlx::query(
            "INSERT INTO mall_return_request
             (id,order_id,order_item_id,tenant_id,member_id,quantity,reason,status,inspection_note,refund_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,'requested',NULL,NULL,$8,$8)",
        )
        .bind(&ret.id)
        .bind(&ret.order_id)
        .bind(&ret.order_item_id)
        .bind(&ret.tenant_id)
        .bind(&ret.member_id)
        .bind(ret.quantity)
        .bind(&ret.reason)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        Ok(ret)
    }
    async fn list_returns(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
        status: Option<&str>,
    ) -> CommerceResult<Vec<ReturnRequest>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_return_request
             WHERE ($1::text IS NULL OR tenant_id=$1)
               AND ($2::text IS NULL OR member_id=$2)
               AND ($3::text IS NULL OR status=$3)
             ORDER BY created_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(member_id)
        .bind(status)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(return_from).collect())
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
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let current = sqlx::query("SELECT status FROM mall_return_request WHERE id=$1 FOR UPDATE")
            .bind(return_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?
            .get::<String, _>("status");
        if !rules::valid_return_transition(&current, status) {
            return Err(CommerceError::Conflict(
                "invalid return status transition".into(),
            ));
        }
        let row = sqlx::query(
            "UPDATE mall_return_request
             SET status=$2, inspection_note=COALESCE($3, inspection_note),
                 refund_id=COALESCE($4, refund_id), updated_at_unix_ms=$5
             WHERE id=$1
             RETURNING *",
        )
        .bind(return_id)
        .bind(status)
        .bind(note)
        .bind(refund_id)
        .bind(now_ms())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        tx.commit().await.map_err(map_err)?;
        Ok(return_from(&row))
    }
}
