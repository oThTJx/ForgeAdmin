use async_trait::async_trait;

use super::*;

use crate::commerce::ordering::domain as rules;

#[async_trait]
impl OrderingStore for PgCommerceStore {
    async fn place_order(
        &self,
        request: CheckoutRequest,
        allowed_merchant: Option<&str>,
    ) -> CommerceResult<Vec<OrderView>> {
        if request.checkout_no.trim().is_empty() || request.buyer_id.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "checkout_no and buyer_id required".into(),
            ));
        }
        if request.items.is_empty() {
            return Err(CommerceError::Invalid("checkout has no items".into()));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let existing_rows = sqlx::query(
            "SELECT id FROM mall_order
             WHERE checkout_no=$1 AND buyer_id=$2
               AND tenant_id IS NOT DISTINCT FROM $3
             ORDER BY created_at_unix_ms",
        )
        .bind(&request.checkout_no)
        .bind(&request.buyer_id)
        .bind(&request.tenant_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        if !existing_rows.is_empty() {
            let mut out = Vec::new();
            for row in existing_rows {
                out.push(load_order_by_id(&mut tx, &row.get::<String, _>("id")).await?);
            }
            tx.commit().await.map_err(map_err)?;
            return Ok(out);
        }

        if let Some(promotion) = request.promotion.as_ref() {
            if request.items.len() != 1
                || request.items[0].sku_id != promotion.sku_id
                || request.items[0].quantity != 1
            {
                return Err(CommerceError::Invalid(
                    "promotion checkout must contain exactly one item".into(),
                ));
            }
        }
        let now = now_ms();
        let mut coupon_use: Option<(String, Coupon)> = None;
        if let Some(claim_id) = request.coupon_claim_id.as_deref() {
            let tenant = request
                .tenant_id
                .as_deref()
                .ok_or_else(|| CommerceError::Invalid("coupon requires a tenant".into()))?;
            let claim = sqlx::query("SELECT * FROM mall_coupon_claim WHERE id=$1 FOR UPDATE")
                .bind(claim_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .ok_or(CommerceError::NotFound)?;
            let claim_tenant: String = claim.get("tenant_id");
            let claim_member: String = claim.get("member_id");
            let claim_status: String = claim.get("status");
            let coupon_id: String = claim.get("coupon_id");
            if claim_tenant != tenant
                || claim_member != request.buyer_id
                || claim_status != "unused"
            {
                return Err(CommerceError::Conflict("coupon claim is not usable".into()));
            }
            let coupon_row = sqlx::query("SELECT * FROM mall_coupon WHERE id=$1")
                .bind(&coupon_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .ok_or(CommerceError::NotFound)?;
            coupon_use = Some((claim_id.to_string(), coupon_from(&coupon_row)));
        }
        let mut groups: std::collections::BTreeMap<String, Vec<(OrderItem, Product, Sku)>> =
            std::collections::BTreeMap::new();
        let mut group_currency: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
        let mut merged: std::collections::BTreeMap<String, i32> = std::collections::BTreeMap::new();
        for line in &request.items {
            if line.quantity <= 0 {
                return Err(CommerceError::Invalid("quantity must be > 0".into()));
            }
            *merged.entry(line.sku_id.clone()).or_default() += line.quantity;
        }
        for (sku_id, quantity) in merged {
            let row = sqlx::query(
                "SELECT s.*, p.title AS product_title, p.status AS product_status,
                        p.deleted AS product_deleted, p.tenant_id AS product_tenant
                 FROM mall_sku s JOIN mall_product p ON p.id = s.product_id
                 WHERE s.id=$1 FOR UPDATE OF s, p",
            )
            .bind(&sku_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?;
            let Some(row) = row else {
                return Err(CommerceError::Invalid(format!("unknown sku {sku_id}")));
            };
            let mut sku = sku_from(&row);
            let product_status: String = row.get("product_status");
            let product_deleted: bool = row.get("product_deleted");
            if product_deleted || product_status != "on_sale" || sku.status != "active" {
                return Err(CommerceError::Conflict(format!("sku {sku_id} not on sale")));
            }
            let product_tenant: Option<String> = row.get("product_tenant");
            if let Some(tenant) = request.tenant_id.as_deref() {
                if product_tenant
                    .as_deref()
                    .is_some_and(|owner| owner != tenant)
                {
                    return Err(CommerceError::NotFound);
                }
            }
            let merchant_id = sku.merchant_id.clone();
            if let Some(allowed) = allowed_merchant {
                if merchant_id != allowed {
                    return Err(CommerceError::Forbidden(
                        "single-merchant mode only sells the default merchant".into(),
                    ));
                }
            }
            let merchant_row =
                sqlx::query("SELECT status, currency FROM mall_merchant WHERE id=$1")
                    .bind(&merchant_id)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(map_err)?;
            let merchant_status: String = merchant_row.get("status");
            if merchant_status != "active" {
                return Err(CommerceError::Conflict("merchant is not active".into()));
            }
            group_currency.insert(merchant_id.clone(), merchant_row.get("currency"));
            let res = sqlx::query(
                "UPDATE mall_sku SET stock=stock-$1, reserved=reserved+$1, version=version+1,
                    updated_at_unix_ms=$2 WHERE id=$3 AND stock >= $1",
            )
            .bind(quantity as i64)
            .bind(now)
            .bind(&sku.id)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            if res.rows_affected() == 0 {
                return Err(CommerceError::Conflict(format!(
                    "insufficient stock for {}",
                    sku.code
                )));
            }
            let flash_row = if request.promotion.is_some() {
                None
            } else {
                sqlx::query(
                    "SELECT i.*, f.id AS sale_id
                 FROM mall_flash_item i
                 JOIN mall_flash_sale f ON f.id = i.sale_id
                 WHERE i.sku_id=$1 AND f.status='active'
                   AND (f.starts_at_unix_ms = 0 OR f.starts_at_unix_ms <= $2)
                   AND (f.ends_at_unix_ms = 0 OR f.ends_at_unix_ms >= $2)
                   AND (
                     ($3::text IS NULL AND f.tenant_id IS NULL)
                     OR ($3::text IS NOT NULL AND (f.tenant_id=$3 OR f.tenant_id IS NULL))
                   )
                 ORDER BY i.price_cents ASC
                 LIMIT 1
                 FOR UPDATE OF i",
                )
                .bind(&sku.id)
                .bind(now)
                .bind(&request.tenant_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
            };
            let mut flash_sale_id: Option<String> = None;
            if let Some(row) = flash_row {
                let item = flash_item_from(&row);
                if item.quota - item.sold >= quantity {
                    let already: i64 = sqlx::query(
                        "SELECT COALESCE(SUM(oi.quantity),0)::bigint
                         FROM mall_order_item oi JOIN mall_order o ON o.id = oi.order_id
                         WHERE o.buyer_id=$1 AND o.status <> 'cancelled'
                           AND o.tenant_id IS NOT DISTINCT FROM $2
                           AND oi.flash_sale_id=$3 AND oi.sku_id=$4",
                    )
                    .bind(&request.buyer_id)
                    .bind(&request.tenant_id)
                    .bind(&item.sale_id)
                    .bind(&sku.id)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(map_err)?
                    .get(0);
                    if already + quantity as i64 <= item.limit_per_member as i64 {
                        let updated = sqlx::query(
                            "UPDATE mall_flash_item SET sold=sold+$2
                             WHERE id=$1 AND quota-sold >= $2",
                        )
                        .bind(&item.id)
                        .bind(quantity)
                        .execute(&mut *tx)
                        .await
                        .map_err(map_err)?;
                        if updated.rows_affected() > 0 {
                            sku.price_cents = item.price_cents;
                            flash_sale_id = Some(item.sale_id);
                        }
                    }
                }
            }
            if let Some(promotion) = request.promotion.as_ref() {
                if promotion.sku_id == sku.id {
                    sku.price_cents = promotion.unit_price_cents;
                }
            }
            let product_row = sqlx::query("SELECT * FROM mall_product WHERE id=$1")
                .bind(&sku.product_id)
                .fetch_one(&mut *tx)
                .await
                .map_err(map_err)?;
            let product = product_from(&product_row);
            let line_total = sku.price_cents * quantity as i64;
            let line_tax = rules::line_tax(line_total, product.tax_bps);
            let item = OrderItem {
                id: String::new(),
                order_id: String::new(),
                product_id: product.id.clone(),
                sku_id: sku.id.clone(),
                product_title: product.title.clone(),
                sku_code: sku.code.clone(),
                spec: sku.spec.clone(),
                unit_price_cents: sku.price_cents,
                quantity,
                total_cents: line_total,
                tax_cents: line_tax,
                flash_sale_id,
                refunded_quantity: 0,
                created_at_unix_ms: now as u64,
            };
            groups
                .entry(merchant_id)
                .or_default()
                .push((item, product, sku));
        }

        let currencies: std::collections::BTreeSet<String> =
            group_currency.values().cloned().collect();
        if currencies.len() > 1 {
            return Err(CommerceError::Conflict(
                "checkout mixes merchant currencies".into(),
            ));
        }
        let currency = currencies
            .into_iter()
            .next()
            .unwrap_or_else(default_currency);
        let subtotal: i64 = groups
            .values()
            .flat_map(|lines| lines.iter())
            .map(|(item, _, _)| item.total_cents)
            .sum();
        let group_totals: std::collections::BTreeMap<String, i64> = groups
            .iter()
            .map(|(merchant, lines)| {
                (
                    merchant.clone(),
                    lines.iter().map(|(item, _, _)| item.total_cents).sum(),
                )
            })
            .collect();
        let (member_growth, points_available, member_discount_bps) =
            if let Some(tenant) = request.tenant_id.as_deref() {
                let account = sqlx::query(
                    "SELECT growth, points FROM mall_member_account
                     WHERE tenant_id=$1 AND member_id=$2 FOR UPDATE",
                )
                .bind(tenant)
                .bind(&request.buyer_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?;
                let (growth, points) = account
                    .as_ref()
                    .map(|row| (row.get::<i64, _>("growth"), row.get::<i64, _>("points")))
                    .unwrap_or((0, 0));
                let level = sqlx::query(
                    "SELECT discount_bps FROM mall_member_level
                     WHERE status='active' AND min_growth <= $1
                       AND (tenant_id=$2 OR tenant_id IS NULL)
                     ORDER BY min_growth DESC LIMIT 1",
                )
                .bind(growth)
                .bind(tenant)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?;
                (
                    growth,
                    points,
                    level
                        .as_ref()
                        .map(|row| row.get::<i32, _>("discount_bps"))
                        .unwrap_or(0),
                )
            } else {
                (0, 0, 0)
            };
        let _ = member_growth;
        let member_discount_total =
            rules::member_discount_total(subtotal, member_discount_bps);
        let mut coupon_total = 0i64;
        let mut discounts: std::collections::BTreeMap<String, i64> =
            std::collections::BTreeMap::new();
        if let Some((_, coupon)) = &coupon_use {
            if coupon.currency != currency {
                return Err(CommerceError::Conflict(
                    "coupon currency does not match checkout".into(),
                ));
            }
            let discount = coupon.discount(subtotal, now as u64)?;
            coupon_total = discount;
            discounts = rules::allocate_across(&group_totals, discount);
        }
        let member_discounts = rules::allocate_across(&group_totals, member_discount_total);
        let remaining_after = (subtotal - coupon_total - member_discount_total).max(0);
        let points_used =
            rules::points_used(request.points_to_use, points_available, remaining_after);
        let points_discounts = rules::allocate_across(&group_totals, points_used);

        let active_reductions = sqlx::query(
            "SELECT * FROM mall_full_reduction
             WHERE status='active' AND currency=$1
               AND (starts_at_unix_ms = 0 OR starts_at_unix_ms <= $2)
               AND (ends_at_unix_ms = 0 OR ends_at_unix_ms >= $2)
               AND ($3::text IS NULL OR tenant_id=$3 OR tenant_id IS NULL)",
        )
        .bind(&currency)
        .bind(now)
        .bind(&request.tenant_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        let reductions: Vec<FullReduction> =
            active_reductions.iter().map(full_reduction_from).collect();
        let mut full_discounts: std::collections::BTreeMap<String, i64> =
            std::collections::BTreeMap::new();
        for (merchant, group_total) in &group_totals {
            if let Some(discount) = rules::best_full_reduction(*group_total, &reductions) {
                full_discounts.insert(merchant.clone(), discount);
            }
        }

        let mut points_applied_total = 0i64;
        let mut created_ids = Vec::new();
        let checkout_no = request.checkout_no.clone();
        let buyer_id = request.buyer_id.clone();
        for (index, (merchant_id, lines)) in groups.into_iter().enumerate() {
            let order_id = id("ord");
            let order_no = format!("{checkout_no}-{:02}-{}", index + 1, order_id);
            let total: i64 = lines.iter().map(|(item, _, _)| item.total_cents).sum();
            let tax_total: i64 = lines.iter().map(|(item, _, _)| item.tax_cents).sum();
            let raw_discount = discounts.get(&merchant_id).copied().unwrap_or(0)
                + full_discounts.get(&merchant_id).copied().unwrap_or(0);
            let raw_member = member_discounts.get(&merchant_id).copied().unwrap_or(0);
            let raw_points = points_discounts.get(&merchant_id).copied().unwrap_or(0);
            let (discount, member_discount, points_discount) =
                rules::clamp_discounts(total, raw_discount, raw_member, raw_points);
            points_applied_total += points_discount;
            let mut freight_bases = Vec::new();
            let mut freight_thresholds = Vec::new();
            for (_, product, _) in &lines {
                if let Some(template_id) = product.freight_template_id.as_deref() {
                    let row = sqlx::query(
                        "SELECT base_cents, free_over_cents, status
                         FROM mall_freight_template WHERE id=$1",
                    )
                    .bind(template_id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(map_err)?;
                    if let Some(row) = row {
                        if row.get::<String, _>("status") == "active" {
                            freight_bases.push(row.get::<i64, _>("base_cents"));
                            let threshold: i64 = row.get("free_over_cents");
                            if threshold > 0 {
                                freight_thresholds.push(threshold);
                            }
                        }
                    }
                }
            }
            let base = freight_bases.into_iter().max().unwrap_or(0);
            let threshold = freight_thresholds.into_iter().max().unwrap_or(0);
            let free_shipping = request
                .promotion
                .as_ref()
                .is_some_and(|promotion| promotion.free_shipping);
            let shipping = rules::shipping_cents(base, threshold, total, free_shipping);
            let payable = rules::payable_cents(
                total,
                discount,
                member_discount,
                points_discount,
                tax_total,
                shipping,
            );
            sqlx::query(
                "INSERT INTO mall_order
                 (id,order_no,checkout_no,merchant_id,buyer_id,status,payment_status,fulfillment_status,
                  total_cents,discount_cents,member_discount_cents,points_discount_cents,shipping_cents,tax_cents,currency,payable_cents,paid_cents,refunded_cents,
                  address,remark,tenant_id,version,created_at_unix_ms)
                 VALUES ($1,$2,$3,$4,$5,'pending_payment','unpaid','unfulfilled',$6,$7,$8,$9,$10,$11,$12,$13,0,0,$14,$15,$16,1,$17)",
            )
            .bind(&order_id)
            .bind(&order_no)
            .bind(&checkout_no)
            .bind(&merchant_id)
            .bind(&buyer_id)
            .bind(total)
            .bind(discount)
            .bind(member_discount)
            .bind(points_discount)
            .bind(shipping)
            .bind(tax_total)
            .bind(&currency)
            .bind(payable)
            .bind(&request.address)
            .bind(&request.remark)
            .bind(&request.tenant_id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(|err| match err {
                sqlx::Error::Database(db) if db.message().contains("unique") => {
                    CommerceError::Conflict("duplicate checkout".into())
                }
                other => map_err(other),
            })?;
            for (mut item, _, _) in lines {
                item.id = id("oit");
                item.order_id = order_id.clone();
                sqlx::query(
                    "INSERT INTO mall_order_item
                     (id,order_id,product_id,sku_id,product_title,sku_code,spec,unit_price_cents,
                      quantity,total_cents,tax_cents,flash_sale_id,refunded_quantity,created_at_unix_ms)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,0,$13)",
                )
                .bind(&item.id)
                .bind(&item.order_id)
                .bind(&item.product_id)
                .bind(&item.sku_id)
                .bind(&item.product_title)
                .bind(&item.sku_code)
                .bind(&item.spec)
                .bind(item.unit_price_cents)
                .bind(item.quantity)
                .bind(item.total_cents)
                .bind(item.tax_cents)
                .bind(&item.flash_sale_id)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
                sqlx::query(
                    "INSERT INTO mall_inventory_ledger
                     (id,sku_id,order_id,delta_stock,delta_reserved,reason,actor,created_at_unix_ms)
                     VALUES ($1,$2,$3,$4,$5,'order_reserve',$6,$7)",
                )
                .bind(id("inv"))
                .bind(&item.sku_id)
                .bind(&order_id)
                .bind(-(item.quantity as i64))
                .bind(item.quantity as i64)
                .bind(&buyer_id)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            }
            insert_event(
                &mut tx,
                &order_id,
                "order_created",
                None,
                Some("pending_payment"),
                Some(&buyer_id),
                None,
            )
            .await?;
            created_ids.push(order_id);
        }
        if let Some((claim_id, _)) = coupon_use {
            sqlx::query(
                "UPDATE mall_coupon_claim
                 SET status='used', order_id=$2, used_at_unix_ms=$3
                 WHERE id=$1",
            )
            .bind(&claim_id)
            .bind(created_ids.first())
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        }
        if points_applied_total > 0 {
            if let Some(tenant) = request.tenant_id.as_deref() {
                let deducted = sqlx::query(
                    "UPDATE mall_member_account
                     SET points = points - $3, version=version+1,
                         updated_at_unix_ms=$4
                     WHERE tenant_id=$1 AND member_id=$2 AND points >= $3",
                )
                .bind(tenant)
                .bind(&request.buyer_id)
                .bind(points_applied_total)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
                if deducted.rows_affected() == 0 {
                    return Err(CommerceError::Conflict(
                        "insufficient points for checkout".into(),
                    ));
                }
                sqlx::query(
                    "INSERT INTO mall_member_ledger
                     (id,tenant_id,member_id,kind,growth_delta,points_delta,order_id,note,created_at_unix_ms)
                     VALUES ($1,$2,$3,'points_redeem',0,$4,$5,$6,$7)",
                )
                .bind(id("mlg"))
                .bind(tenant)
                .bind(&request.buyer_id)
                .bind(-points_applied_total)
                .bind(created_ids.first())
                .bind("checkout points")
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            }
        }
        let mut out = Vec::new();
        for order_id in created_ids {
            out.push(load_order_by_id(&mut tx, &order_id).await?);
        }
        tx.commit().await.map_err(map_err)?;
        Ok(out)
    }
    async fn list_orders(&self, filter: OrderFilter) -> CommerceResult<Vec<OrderView>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_order
             WHERE ($1::text IS NULL OR merchant_id=$1)
               AND ($2::text IS NULL OR buyer_id=$2)
               AND ($3::text IS NULL OR status=$3)
               AND ($4::text IS NULL OR checkout_no=$4)
               AND ($5::text IS NULL OR tenant_id=$5)
             ORDER BY created_at_unix_ms DESC
             LIMIT $6 OFFSET $7",
        )
        .bind(&filter.merchant_id)
        .bind(&filter.buyer_id)
        .bind(&filter.status)
        .bind(&filter.checkout_no)
        .bind(&filter.tenant_id)
        .bind(filter.limit.unwrap_or(i64::MAX))
        .bind(filter.offset.unwrap_or(0))
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(load_order_view(&mut tx, order_from(&row)).await?);
        }
        tx.commit().await.map_err(map_err)?;
        Ok(out)
    }
    async fn count_orders(&self, filter: &OrderFilter) -> CommerceResult<u64> {
        let row = sqlx::query(
            "SELECT COUNT(*)::bigint AS total FROM mall_order
             WHERE ($1::text IS NULL OR merchant_id=$1)
               AND ($2::text IS NULL OR buyer_id=$2)
               AND ($3::text IS NULL OR status=$3)
               AND ($4::text IS NULL OR checkout_no=$4)
               AND ($5::text IS NULL OR tenant_id=$5)",
        )
        .bind(&filter.merchant_id)
        .bind(&filter.buyer_id)
        .bind(&filter.status)
        .bind(&filter.checkout_no)
        .bind(&filter.tenant_id)
        .fetch_one(self.pool())
        .await
        .map_err(map_err)?;
        Ok(row.get::<i64, _>("total") as u64)
    }
    async fn get_order(&self, order_id: &str) -> CommerceResult<Option<OrderView>> {
        let row = sqlx::query("SELECT * FROM mall_order WHERE id=$1")
            .bind(order_id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let view = load_order_view(&mut tx, order_from(&row)).await?;
        tx.commit().await.map_err(map_err)?;
        Ok(Some(view))
    }
    async fn mark_paid(&self, paid: PaidOrder) -> CommerceResult<OrderView> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_order WHERE id=$1 FOR UPDATE")
            .bind(&paid.order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let order = order_from(&row);
        if !rules::can_mark_paid(&order.status) {
            return Err(CommerceError::Conflict(
                "order is not pending payment".into(),
            ));
        }
        if paid.amount_cents != order.payable_cents {
            return Err(CommerceError::Invalid("payment amount mismatch".into()));
        }
        let bps = sqlx::query("SELECT commission_bps FROM mall_merchant WHERE id=$1")
            .bind(&order.merchant_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_err)?
            .get::<i32, _>("commission_bps");
        let now = now_ms();
        sqlx::query(
            "UPDATE mall_order SET status='paid', payment_status='paid', paid_cents=$2,
                paid_at_unix_ms=$3, version=version+1 WHERE id=$1",
        )
        .bind(&order.id)
        .bind(paid.amount_cents)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query(
            "INSERT INTO mall_order_payment
             (id,order_id,provider,channel,amount_cents,status,external_no,gateway_attempt_id,paid_at_unix_ms,created_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,'paid',$6,$7,$8,$9,$9)",
        )
        .bind(id("pay"))
        .bind(&order.id)
        .bind(&paid.provider)
        .bind(&paid.channel)
        .bind(paid.amount_cents)
        .bind(&paid.external_no)
        .bind(&paid.gateway_attempt_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        if let Some(tenant) = order.tenant_id.as_deref() {
            let points = rules::points_earned(paid.amount_cents);
            if points > 0 {
                sqlx::query(
                    "INSERT INTO mall_member_account (tenant_id, member_id)
                     VALUES ($1,$2) ON CONFLICT (tenant_id, tenant_product_id, member_id) DO NOTHING",
                )
                .bind(tenant)
                .bind(&order.buyer_id)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
                sqlx::query(
                    "UPDATE mall_member_account
                     SET points=points+$3, growth=growth+$3,
                         level_id=(
                           SELECT id FROM mall_member_level
                           WHERE status='active' AND min_growth <= mall_member_account.growth + $3
                             AND (tenant_id=$1 OR tenant_id IS NULL)
                           ORDER BY min_growth DESC LIMIT 1
                         ),
                         version=version+1, updated_at_unix_ms=$4
                     WHERE tenant_id=$1 AND member_id=$2",
                )
                .bind(tenant)
                .bind(&order.buyer_id)
                .bind(points)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
                sqlx::query(
                    "INSERT INTO mall_member_ledger
                     (id,tenant_id,member_id,kind,growth_delta,points_delta,order_id,note,created_at_unix_ms)
                     VALUES ($1,$2,$3,'order_paid',$4,$4,$5,NULL,$6)",
                )
                .bind(id("mlg"))
                .bind(tenant)
                .bind(&order.buyer_id)
                .bind(points)
                .bind(&order.id)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            }
        }
        sqlx::query(
            "UPDATE mall_product p SET sales = p.sales + sold.qty
             FROM (
                 SELECT product_id, SUM(quantity)::bigint AS qty
                 FROM mall_order_item WHERE order_id=$1 GROUP BY product_id
             ) sold
             WHERE p.id = sold.product_id",
        )
        .bind(&order.id)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        insert_ledger(
            &mut tx,
            &order.merchant_id,
            order.tenant_id.as_deref(),
            &order.id,
            "order_paid",
            paid.amount_cents,
            now,
        )
        .await?;
        let fee = rules::commission_fee(paid.amount_cents, bps);
        if fee > 0 {
            insert_ledger(
                &mut tx,
                &order.merchant_id,
                order.tenant_id.as_deref(),
                &order.id,
                "commission",
                -fee,
                now,
            )
            .await?;
        }
        insert_event(
            &mut tx,
            &order.id,
            "order_paid",
            Some("pending_payment"),
            Some("paid"),
            paid.actor.as_deref(),
            None,
        )
        .await?;
        let view = load_order_by_id(&mut tx, &order.id).await?;
        let tenant = crate::outbox::tenant_scope(order.tenant_id.as_deref())?;
        let lines = view
            .items
            .iter()
            .map(|item| forge_module_mall_api::OrderLineV1 {
                product_id: item.product_id.clone(),
                sku_id: item.sku_id.clone(),
                quantity: item.quantity as i64,
                line_paid_cents: item.total_cents,
            })
            .collect();
        let payload = forge_module_mall_api::OrderSettledV1::new(
            order.id.clone(),
            order.buyer_id.clone(),
            paid.amount_cents,
            order.currency.clone(),
            lines,
        )
        .with_region(super::order_region(&order.address));
        let event = forge_contracts::events::EventEnvelope::new(
            tenant,
            forge_module_mall_api::EVENT_ORDER_SETTLED_V1,
            serde_json::to_value(payload).map_err(|e| CommerceError::Storage(e.to_string()))?,
        )
        .version(1);
        crate::outbox::append_event(&mut tx, &event).await?;
        tx.commit().await.map_err(map_err)?;
        Ok(view)
    }
    async fn ship_order(&self, ship: ShipOrder) -> CommerceResult<OrderView> {
        if ship.carrier.trim().is_empty() || ship.tracking_no.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "carrier and tracking_no required".into(),
            ));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_order WHERE id=$1 FOR UPDATE")
            .bind(&ship.order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let order = order_from(&row);
        if !rules::can_ship(&order.status) {
            return Err(CommerceError::Conflict("only paid orders can ship".into()));
        }
        let items = sqlx::query("SELECT sku_id, quantity FROM mall_order_item WHERE order_id=$1")
            .bind(&order.id)
            .fetch_all(&mut *tx)
            .await
            .map_err(map_err)?;
        let now = now_ms();
        for item in items {
            let sku_id: String = item.get("sku_id");
            let quantity: i32 = item.get("quantity");
            sqlx::query(
                "UPDATE mall_sku SET reserved = GREATEST(reserved - $1, 0), version=version+1
                 WHERE id=$2",
            )
            .bind(quantity as i64)
            .bind(&sku_id)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            sqlx::query(
                "INSERT INTO mall_inventory_ledger
                 (id,sku_id,order_id,delta_stock,delta_reserved,reason,actor,created_at_unix_ms)
                 VALUES ($1,$2,$3,0,$4,'order_ship',$5,$6)",
            )
            .bind(id("inv"))
            .bind(&sku_id)
            .bind(&order.id)
            .bind(-(quantity as i64))
            .bind(&ship.actor)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        }
        sqlx::query(
            "UPDATE mall_order SET status='shipped', fulfillment_status='shipped',
                shipped_at_unix_ms=$2, version=version+1 WHERE id=$1",
        )
        .bind(&order.id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query(
            "INSERT INTO mall_shipment
             (id,order_id,carrier,tracking_no,status,shipped_at_unix_ms,delivered_at_unix_ms)
             VALUES ($1,$2,$3,$4,'shipped',$5,NULL)",
        )
        .bind(id("shp"))
        .bind(&order.id)
        .bind(&ship.carrier)
        .bind(&ship.tracking_no)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        insert_event(
            &mut tx,
            &order.id,
            "order_shipped",
            Some("paid"),
            Some("shipped"),
            ship.actor.as_deref(),
            None,
        )
        .await?;
        let view = load_order_by_id(&mut tx, &order.id).await?;
        tx.commit().await.map_err(map_err)?;
        Ok(view)
    }
    async fn deliver_order(&self, order_id: &str, actor: &str) -> CommerceResult<OrderView> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_order WHERE id=$1 FOR UPDATE")
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let order = order_from(&row);
        if !rules::can_deliver(&order.status) {
            return Err(CommerceError::Conflict(
                "only shipped orders can complete".into(),
            ));
        }
        let now = now_ms();
        sqlx::query(
            "UPDATE mall_order SET status='completed', fulfillment_status='delivered',
                completed_at_unix_ms=$2, version=version+1 WHERE id=$1",
        )
        .bind(order_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query(
            "UPDATE mall_shipment SET status='delivered', delivered_at_unix_ms=$2
             WHERE order_id=$1 AND status='shipped'",
        )
        .bind(order_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        insert_event(
            &mut tx,
            order_id,
            "order_completed",
            Some("shipped"),
            Some("completed"),
            Some(actor),
            None,
        )
        .await?;
        let view = load_order_by_id(&mut tx, order_id).await?;
        tx.commit().await.map_err(map_err)?;
        Ok(view)
    }
    async fn cancel_order(
        &self,
        order_id: &str,
        actor: &str,
        note: Option<&str>,
    ) -> CommerceResult<OrderView> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_order WHERE id=$1 FOR UPDATE")
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let order = order_from(&row);
        if !rules::can_cancel(&order.status) {
            return Err(CommerceError::Conflict(
                "only unpaid orders can be cancelled; refund paid orders".into(),
            ));
        }
        let items = sqlx::query(
            "SELECT sku_id, quantity, flash_sale_id FROM mall_order_item WHERE order_id=$1",
        )
        .bind(order_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        let now = now_ms();
        for item in items {
            let sku_id: String = item.get("sku_id");
            let quantity: i32 = item.get("quantity");
            let flash_sale_id: Option<String> = item.get("flash_sale_id");
            sqlx::query(
                "UPDATE mall_sku SET stock=stock+$1, reserved=GREATEST(reserved-$1,0),
                    version=version+1 WHERE id=$2",
            )
            .bind(quantity as i64)
            .bind(&sku_id)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            if let Some(sale_id) = flash_sale_id {
                sqlx::query(
                    "UPDATE mall_flash_item SET sold=GREATEST(sold-$1,0)
                     WHERE sale_id=$2 AND sku_id=$3",
                )
                .bind(quantity)
                .bind(sale_id)
                .bind(&sku_id)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            }
            sqlx::query(
                "INSERT INTO mall_inventory_ledger
                 (id,sku_id,order_id,delta_stock,delta_reserved,reason,actor,created_at_unix_ms)
                 VALUES ($1,$2,$3,$4,$5,'order_cancel_release',$6,$7)",
            )
            .bind(id("inv"))
            .bind(&sku_id)
            .bind(order_id)
            .bind(quantity as i64)
            .bind(-(quantity as i64))
            .bind(actor)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        }
        sqlx::query(
            "UPDATE mall_order SET status='cancelled', cancelled_at_unix_ms=$2, version=version+1
             WHERE id=$1",
        )
        .bind(order_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        insert_event(
            &mut tx,
            order_id,
            "order_cancelled",
            Some("pending_payment"),
            Some("cancelled"),
            Some(actor),
            note,
        )
        .await?;
        let claim = sqlx::query("SELECT id FROM mall_coupon_claim WHERE order_id=$1 LIMIT 1")
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?;
        if let Some(claim) = claim {
            let others: i64 = sqlx::query(
                "SELECT COUNT(*)::bigint FROM mall_order
                 WHERE checkout_no=$1 AND id <> $2 AND status <> 'cancelled'",
            )
            .bind(&order.checkout_no)
            .bind(order_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_err)?
            .get(0);
            if others == 0 {
                sqlx::query(
                    "UPDATE mall_coupon_claim
                     SET status='unused', order_id=NULL, used_at_unix_ms=NULL
                     WHERE id=$1",
                )
                .bind(claim.get::<String, _>("id"))
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            }
        }
        let view = load_order_by_id(&mut tx, order_id).await?;
        tx.commit().await.map_err(map_err)?;
        Ok(view)
    }
    async fn expire_pending_orders(&self, before_unix_ms: u64) -> CommerceResult<usize> {
        let rows = sqlx::query(
            "SELECT id FROM mall_order
             WHERE status='pending_payment' AND created_at_unix_ms < $1
             ORDER BY created_at_unix_ms
             LIMIT 100",
        )
        .bind(before_unix_ms as i64)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        let ids: Vec<String> = rows.iter().map(|row| row.get("id")).collect();
        let mut expired = 0;
        for id in ids {
            if self
                .cancel_order(&id, "system:timeout", Some("payment timeout"))
                .await
                .is_ok()
            {
                expired += 1;
            }
        }
        Ok(expired)
    }
    async fn list_shipment_events(&self, order_id: &str) -> CommerceResult<Vec<ShipmentEvent>> {
        let rows = sqlx::query(
            "SELECT e.* FROM mall_shipment_event e
             JOIN mall_shipment s ON s.id = e.shipment_id
             WHERE s.order_id=$1
             ORDER BY e.occurred_at_unix_ms DESC",
        )
        .bind(order_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(shipment_event_from).collect())
    }
    async fn append_shipment_event(
        &self,
        order_id: &str,
        shipment_id: Option<&str>,
        status: &str,
        description: Option<&str>,
        occurred_at_unix_ms: u64,
    ) -> CommerceResult<ShipmentEvent> {
        if status.trim().is_empty() {
            return Err(CommerceError::Invalid("shipment status required".into()));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let shipment_id: String = sqlx::query(
            "SELECT id FROM mall_shipment
             WHERE order_id=$1 AND ($2::text IS NULL OR id=$2)
             ORDER BY shipped_at_unix_ms DESC LIMIT 1",
        )
        .bind(order_id)
        .bind(shipment_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?
        .get("id");
        let now = now_ms();
        let event = ShipmentEvent {
            id: id("shev"),
            shipment_id,
            status: status.trim().to_string(),
            description: description.map(str::to_string),
            occurred_at_unix_ms,
            created_at_unix_ms: now as u64,
        };
        sqlx::query(
            "INSERT INTO mall_shipment_event
             (id,shipment_id,status,description,occurred_at_unix_ms,created_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6)",
        )
        .bind(&event.id)
        .bind(&event.shipment_id)
        .bind(&event.status)
        .bind(&event.description)
        .bind(event.occurred_at_unix_ms as i64)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        Ok(event)
    }
}
