use async_trait::async_trait;

use super::*;

use crate::commerce::ordering::domain as rules;

#[async_trait]
impl OrderingStore for MemoryCommerceStore {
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
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let existing: Vec<OrderView> = state
            .orders
            .values()
            .filter(|o| {
                o.order.checkout_no == request.checkout_no
                    && o.order.buyer_id == request.buyer_id
                    && o.order.tenant_id == request.tenant_id
            })
            .cloned()
            .collect();
        if !existing.is_empty() {
            return Ok(existing);
        }

        let mut merged: BTreeMap<String, i32> = BTreeMap::new();
        for line in &request.items {
            if line.quantity <= 0 {
                return Err(CommerceError::Invalid("quantity must be > 0".into()));
            }
            *merged.entry(line.sku_id.clone()).or_default() += line.quantity;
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
        let flash_now = now_ms();
        let mut flash_for_sku: BTreeMap<String, (String, i64)> = BTreeMap::new();
        let mut flash_sold: BTreeMap<(String, String), i32> = BTreeMap::new();
        let mut groups: BTreeMap<String, Vec<(Product, Sku, i32)>> = BTreeMap::new();
        for (sku_id, quantity) in merged {
            let Some((product, mut sku)) = state.products.values().find_map(|p| {
                p.skus
                    .iter()
                    .find(|s| s.id == sku_id)
                    .cloned()
                    .map(|s| (p.product.clone(), s))
            }) else {
                return Err(CommerceError::Invalid(format!("unknown sku {sku_id}")));
            };
            if product.deleted || product.status != "on_sale" || sku.status != "active" {
                return Err(CommerceError::Conflict(format!("sku {sku_id} not on sale")));
            }
            if let Some(tenant) = request.tenant_id.as_deref() {
                if product
                    .tenant_id
                    .as_deref()
                    .is_some_and(|owner| owner != tenant)
                {
                    return Err(CommerceError::NotFound);
                }
            }
            if let Some(allowed) = allowed_merchant {
                if product.merchant_id != allowed {
                    return Err(CommerceError::Forbidden(
                        "single-merchant mode only sells the default merchant".into(),
                    ));
                }
            }
            let merchant = state
                .merchants
                .get(&product.merchant_id)
                .ok_or_else(|| CommerceError::Invalid("unknown merchant".into()))?;
            if merchant.status != "active" {
                return Err(CommerceError::Conflict("merchant is not active".into()));
            }
            if sku.stock < quantity as i64 {
                return Err(CommerceError::Conflict(format!(
                    "insufficient stock for {}",
                    sku.code
                )));
            }
            let flash = state
                .flash_sales
                .values()
                .filter(|sale| {
                    sale.status == "active"
                        && (sale.starts_at_unix_ms == 0 || flash_now >= sale.starts_at_unix_ms)
                        && (sale.ends_at_unix_ms == 0 || flash_now <= sale.ends_at_unix_ms)
                        && match request.tenant_id.as_deref() {
                            Some(tenant) => {
                                sale.tenant_id.as_deref() == Some(tenant)
                                    || sale.tenant_id.is_none()
                            }
                            None => sale.tenant_id.is_none(),
                        }
                })
                .find_map(|sale| {
                    sale.items
                        .iter()
                        .find(|item| item.sku_id == sku.id && item.quota - item.sold >= quantity)
                        .map(|item| (sale.id.clone(), item.clone()))
                });
            if let Some((sale_id, item)) = flash {
                let already: i32 = state
                    .orders
                    .values()
                    .filter(|order| {
                        order.order.buyer_id == request.buyer_id
                            && order.order.status != "cancelled"
                            && order.order.tenant_id == request.tenant_id
                    })
                    .flat_map(|order| order.items.iter())
                    .filter(|item| {
                        item.flash_sale_id.as_deref() == Some(sale_id.as_str())
                            && item.sku_id == sku.id
                    })
                    .map(|item| item.quantity)
                    .sum();
                if already + quantity > item.limit_per_member {
                    return Err(CommerceError::Conflict(
                        "flash sale member limit reached".into(),
                    ));
                }
                sku.price_cents = item.price_cents;
                flash_for_sku.insert(sku.id.clone(), (sale_id.clone(), item.price_cents));
                *flash_sold.entry((sale_id, sku.id.clone())).or_default() += quantity;
            }
            if let Some(promotion) = request.promotion.as_ref() {
                if promotion.sku_id == sku.id {
                    sku.price_cents = promotion.unit_price_cents;
                    flash_for_sku.remove(&sku.id);
                    flash_sold.retain(|(_, sku_id), _| sku_id != &sku.id);
                }
            }
            groups
                .entry(product.merchant_id.clone())
                .or_default()
                .push((product, sku, quantity));
        }

        let currencies: std::collections::BTreeSet<String> = groups
            .keys()
            .filter_map(|merchant| state.merchants.get(merchant).map(|m| m.currency.clone()))
            .collect();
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
            .map(|(_, sku, quantity)| sku.price_cents * *quantity as i64)
            .sum();
        let group_totals: BTreeMap<String, i64> = groups
            .iter()
            .map(|(merchant, lines)| {
                (
                    merchant.clone(),
                    lines
                        .iter()
                        .map(|(_, sku, quantity)| sku.price_cents * *quantity as i64)
                        .sum(),
                )
            })
            .collect();
        let member = request.tenant_id.as_deref().and_then(|tenant| {
            state
                .member_accounts
                .get(&(tenant.to_string(), request.buyer_id.clone()))
                .cloned()
        });
        let member_level = request.tenant_id.as_deref().and_then(|tenant| {
            member
                .as_ref()
                .and_then(|account| resolve_level(&state.member_levels, tenant, account.growth))
        });
        let member_discount_total = member_level
            .as_ref()
            .map(|level| rules::member_discount_total(subtotal, level.discount_bps))
            .unwrap_or(0);
        let mut coupon_use: Option<(String, String)> = None;
        let mut coupon_total = 0i64;
        let mut discounts: BTreeMap<String, i64> = BTreeMap::new();
        if let Some(claim_id) = request.coupon_claim_id.as_deref() {
            let tenant = request
                .tenant_id
                .as_deref()
                .ok_or_else(|| CommerceError::Invalid("coupon requires a tenant".into()))?;
            let claim = state
                .claims
                .get(claim_id)
                .cloned()
                .ok_or(CommerceError::NotFound)?;
            if claim.tenant_id != tenant
                || claim.member_id != request.buyer_id
                || claim.status != "unused"
            {
                return Err(CommerceError::Conflict("coupon claim is not usable".into()));
            }
            let coupon = state
                .coupons
                .get(&claim.coupon_id)
                .cloned()
                .ok_or(CommerceError::NotFound)?;
            if coupon.currency != currency {
                return Err(CommerceError::Conflict(
                    "coupon currency does not match checkout".into(),
                ));
            }
            let discount = coupon_discount(&coupon, subtotal)?;
            coupon_total = discount;
            discounts = rules::allocate_across(&group_totals, discount);
            coupon_use = Some((claim.id, coupon.id));
        }
        let member_discounts = rules::allocate_across(&group_totals, member_discount_total);
        let remaining_after = (subtotal - coupon_total - member_discount_total).max(0);
        let points_available = member.as_ref().map(|account| account.points).unwrap_or(0);
        let points_used = rules::points_used(request.points_to_use, points_available, remaining_after);
        let points_discounts = rules::allocate_across(&group_totals, points_used);

        let now = now_ms();
        let mut full_discounts: BTreeMap<String, i64> = BTreeMap::new();
        let active_reductions: Vec<FullReduction> = state
            .full_reductions
            .values()
            .filter(|row| {
                row.status == "active"
                    && row.currency == currency
                    && (row.starts_at_unix_ms == 0 || now >= row.starts_at_unix_ms)
                    && (row.ends_at_unix_ms == 0 || now <= row.ends_at_unix_ms)
                    && request.tenant_id.as_deref().is_none_or(|tenant| {
                        row.tenant_id.as_deref() == Some(tenant) || row.tenant_id.is_none()
                    })
            })
            .cloned()
            .collect();
        for (merchant, group_total) in &group_totals {
            if let Some(discount) = rules::best_full_reduction(*group_total, &active_reductions) {
                full_discounts.insert(merchant.clone(), discount);
            }
        }

        let mut points_applied_total = 0i64;
        let mut created = Vec::new();
        let mut seq = 0u32;
        for (merchant_id, lines) in groups {
            seq += 1;
            let order_id = id("ord");
            let order_no = format!("{}-{:02}-{}", request.checkout_no, seq, order_id);
            let group_total: i64 = lines
                .iter()
                .map(|(_, sku, quantity)| sku.price_cents * *quantity as i64)
                .sum();
            let shipping = {
                let mut bases = Vec::new();
                let mut free_thresholds = Vec::new();
                for (product, _, _) in &lines {
                    if let Some(template_id) = product.freight_template_id.as_deref() {
                        if let Some(template) = state.freight_templates.get(template_id) {
                            if template.status == "active" {
                                bases.push(template.base_cents);
                                if template.free_over_cents > 0 {
                                    free_thresholds.push(template.free_over_cents);
                                }
                            }
                        }
                    }
                }
                let base = bases.into_iter().max().unwrap_or(0);
                let threshold = free_thresholds.into_iter().max().unwrap_or(0);
                let free_shipping = request
                    .promotion
                    .as_ref()
                    .is_some_and(|promotion| promotion.free_shipping);
                rules::shipping_cents(base, threshold, group_total, free_shipping)
            };
            let mut total = 0i64;
            let mut tax_total = 0i64;
            let mut items = Vec::new();
            for (product, mut sku, quantity) in lines {
                for view in state.products.values_mut() {
                    if let Some(row) = view.skus.iter_mut().find(|s| s.id == sku.id) {
                        row.stock -= quantity as i64;
                        row.reserved += quantity as i64;
                        row.version += 1;
                        sku = row.clone();
                    }
                }
                if let Some((_, flash_price)) = flash_for_sku.get(&sku.id) {
                    sku.price_cents = *flash_price;
                }
                if let Some(promotion) = request.promotion.as_ref() {
                    if promotion.sku_id == sku.id {
                        sku.price_cents = promotion.unit_price_cents;
                    }
                }
                let line_total = sku.price_cents * quantity as i64;
                let line_tax = rules::line_tax(line_total, product.tax_bps);
                tax_total += line_tax;
                total += line_total;
                state.inventory.push(InventoryLedger {
                    id: id("inv"),
                    sku_id: sku.id.clone(),
                    order_id: Some(order_id.clone()),
                    delta_stock: -(quantity as i64),
                    delta_reserved: quantity as i64,
                    reason: "order_reserve".into(),
                    actor: Some(request.buyer_id.clone()),
                    created_at_unix_ms: now,
                });
                let item_flash_sale_id = flash_for_sku
                    .get(&sku.id)
                    .map(|(sale_id, _)| sale_id.clone());
                items.push(OrderItem {
                    id: id("oit"),
                    order_id: order_id.clone(),
                    product_id: product.id,
                    sku_id: sku.id,
                    product_title: product.title,
                    sku_code: sku.code,
                    spec: sku.spec,
                    unit_price_cents: sku.price_cents,
                    quantity,
                    total_cents: line_total,
                    tax_cents: line_tax,
                    flash_sale_id: item_flash_sale_id,
                    refunded_quantity: 0,
                    created_at_unix_ms: now,
                });
            }
            let raw_discount = discounts.get(&merchant_id).copied().unwrap_or(0)
                + full_discounts.get(&merchant_id).copied().unwrap_or(0);
            let raw_member = member_discounts.get(&merchant_id).copied().unwrap_or(0);
            let raw_points = points_discounts.get(&merchant_id).copied().unwrap_or(0);
            let (discount, member_discount, points_discount) =
                rules::clamp_discounts(total, raw_discount, raw_member, raw_points);
            points_applied_total += points_discount;
            let order = Order {
                id: order_id.clone(),
                order_no,
                checkout_no: request.checkout_no.clone(),
                merchant_id,
                buyer_id: request.buyer_id.clone(),
                status: rules::STATUS_PENDING_PAYMENT.into(),
                payment_status: "unpaid".into(),
                fulfillment_status: "unfulfilled".into(),
                total_cents: total,
                discount_cents: discount,
                member_discount_cents: member_discount,
                points_discount_cents: points_discount,
                shipping_cents: shipping,
                tax_cents: tax_total,
                currency: currency.clone(),
                payable_cents: rules::payable_cents(
                    total,
                    discount,
                    member_discount,
                    points_discount,
                    tax_total,
                    shipping,
                ),
                paid_cents: 0,
                refunded_cents: 0,
                address: request.address.clone(),
                remark: request.remark.clone(),
                tenant_id: request.tenant_id.clone(),
                version: 1,
                created_at_unix_ms: now,
                paid_at_unix_ms: None,
                shipped_at_unix_ms: None,
                completed_at_unix_ms: None,
                cancelled_at_unix_ms: None,
            };
            let mut view = OrderView {
                order,
                items,
                events: Vec::new(),
                payments: Vec::new(),
                shipments: Vec::new(),
                refunds: Vec::new(),
            };
            add_event(
                &mut view,
                "order_created",
                None,
                Some("pending_payment"),
                Some(request.buyer_id.as_str()),
                None,
            );
            state.orders.insert(order_id.clone(), view.clone());
            created.push(view);
        }
        if let Some((claim_id, _coupon_id)) = coupon_use {
            if let Some(claim) = state.claims.get_mut(&claim_id) {
                claim.status = "used".into();
                claim.order_id = created.first().map(|order| order.order.id.clone());
                claim.used_at_unix_ms = Some(now);
            }
        }
        for ((sale_id, sku_id), quantity) in flash_sold {
            if let Some(sale) = state.flash_sales.get_mut(&sale_id) {
                if let Some(item) = sale.items.iter_mut().find(|item| item.sku_id == sku_id) {
                    item.sold += quantity;
                }
            }
        }
        if points_applied_total > 0 {
            if let Some(tenant) = request.tenant_id.as_deref() {
                let key = (tenant.to_string(), request.buyer_id.clone());
                if let Some(account) = state.member_accounts.get_mut(&key) {
                    account.points = (account.points - points_applied_total).max(0);
                    account.version += 1;
                    account.updated_at_unix_ms = now;
                }
                state.member_ledger.push(MemberLedgerEntry {
                    id: id("mlg"),
                    tenant_id: tenant.to_string(),
                    member_id: request.buyer_id.clone(),
                    kind: "points_redeem".into(),
                    growth_delta: 0,
                    points_delta: -points_applied_total,
                    order_id: created.first().map(|order| order.order.id.clone()),
                    note: Some("checkout points".into()),
                    created_at_unix_ms: now,
                });
            }
        }
        Ok(created)
    }
    async fn list_orders(&self, filter: OrderFilter) -> CommerceResult<Vec<OrderView>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut out: Vec<OrderView> = state
            .orders
            .values()
            .filter(|o| {
                filter
                    .merchant_id
                    .as_deref()
                    .map(|m| o.order.merchant_id == m)
                    .unwrap_or(true)
            })
            .filter(|o| {
                filter
                    .buyer_id
                    .as_deref()
                    .map(|b| o.order.buyer_id == b)
                    .unwrap_or(true)
            })
            .filter(|o| {
                filter
                    .status
                    .as_deref()
                    .map(|s| o.order.status == s)
                    .unwrap_or(true)
            })
            .filter(|o| {
                filter
                    .checkout_no
                    .as_deref()
                    .map(|c| o.order.checkout_no == c)
                    .unwrap_or(true)
            })
            .filter(|o| {
                filter
                    .tenant_id
                    .as_deref()
                    .map(|t| o.order.tenant_id.as_deref() == Some(t))
                    .unwrap_or(true)
            })
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.order.created_at_unix_ms));
        let offset = filter.offset.unwrap_or(0).max(0) as usize;
        let limit = filter.limit.unwrap_or(i64::MAX).max(0) as usize;
        Ok(out.into_iter().skip(offset).take(limit).collect())
    }
    async fn count_orders(&self, filter: &OrderFilter) -> CommerceResult<u64> {
        let mut filter = filter.clone();
        filter.limit = None;
        filter.offset = None;
        Ok(self.list_orders(filter).await?.len() as u64)
    }
    async fn get_order(&self, order_id: &str) -> CommerceResult<Option<OrderView>> {
        let state_handle = self.scope_state();
        let found = state_handle
            .lock()
            .expect("commerce")
            .orders
            .get(order_id)
            .cloned();
        Ok(found)
    }
    async fn mark_paid(&self, paid: PaidOrder) -> CommerceResult<OrderView> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let merchant_bps = {
            let order = state
                .orders
                .get(&paid.order_id)
                .ok_or(CommerceError::NotFound)?;
            order.order.status.clone()
        };
        if !rules::can_mark_paid(&merchant_bps) {
            return Err(CommerceError::Conflict(
                "order is not pending payment".into(),
            ));
        }
        if paid.amount_cents != state.orders[&paid.order_id].order.payable_cents {
            return Err(CommerceError::Invalid("payment amount mismatch".into()));
        }
        let now = now_ms();
        let bps = {
            let merchant_id = state.orders[&paid.order_id].order.merchant_id.clone();
            state
                .merchants
                .get(&merchant_id)
                .map(|m| m.commission_bps)
                .unwrap_or(0)
        };
        {
            let order = state
                .orders
                .get_mut(&paid.order_id)
                .ok_or(CommerceError::NotFound)?;
            order.order.status = rules::STATUS_PAID.into();
            order.order.payment_status = "paid".into();
            order.order.paid_cents = paid.amount_cents;
            order.order.paid_at_unix_ms = Some(now);
            order.order.version += 1;
            order.payments.push(PaymentRecord {
                id: id("pay"),
                order_id: order.order.id.clone(),
                provider: paid.provider.clone(),
                channel: paid.channel.clone(),
                amount_cents: paid.amount_cents,
                status: "paid".into(),
                external_no: paid.external_no.clone(),
                gateway_attempt_id: paid.gateway_attempt_id.clone(),
                paid_at_unix_ms: now,
                created_at_unix_ms: now,
            });
            add_event(
                order,
                "order_paid",
                Some("pending_payment"),
                Some("paid"),
                paid.actor.as_deref(),
                None,
            );
        }
        {
            let view = state
                .orders
                .get(&paid.order_id)
                .cloned()
                .ok_or(CommerceError::NotFound)?;
            let tenant = crate::outbox::tenant_scope(view.order.tenant_id.as_deref())?;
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
                view.order.id.clone(),
                view.order.buyer_id.clone(),
                paid.amount_cents,
                view.order.currency.clone(),
                lines,
            )
            .with_region(super::order_region(&view.order.address));
            let event = forge_contracts::events::EventEnvelope::new(
                tenant,
                forge_module_mall_api::EVENT_ORDER_SETTLED_V1,
                serde_json::to_value(payload)
                    .map_err(|e| CommerceError::Storage(e.to_string()))?,
            )
            .version(1);
            state.outbox.push(event);
        }
        let sold: Vec<(String, i64)> = state.orders[&paid.order_id]
            .items
            .iter()
            .map(|item| (item.product_id.clone(), item.quantity as i64))
            .collect();
        for (product_id, quantity) in sold {
            if let Some(view) = state.products.get_mut(&product_id) {
                view.product.sales += quantity;
            }
        }
        let merchant_id = state.orders[&paid.order_id].order.merchant_id.clone();
        let tenant_id = state.orders[&paid.order_id].order.tenant_id.clone();
        if let Some(tenant) = tenant_id.as_deref() {
            let points = rules::points_earned(paid.amount_cents);
            if points > 0 {
                let key = (
                    tenant.to_string(),
                    state.orders[&paid.order_id].order.buyer_id.clone(),
                );
                let growth = {
                    let account =
                        state
                            .member_accounts
                            .entry(key.clone())
                            .or_insert_with(|| MemberAccount {
                                tenant_id: tenant.to_string(),
                                member_id: key.1.clone(),
                                level_id: None,
                                growth: 0,
                                points: 0,
                                version: 1,
                                updated_at_unix_ms: now,
                            });
                    account.points += points;
                    account.growth += points;
                    account.version += 1;
                    account.updated_at_unix_ms = now;
                    account.growth
                };
                let level = resolve_level(&state.member_levels, tenant, growth);
                if let Some(account) = state.member_accounts.get_mut(&key) {
                    account.level_id = level.as_ref().map(|level| level.id.clone());
                }
                state.member_ledger.push(MemberLedgerEntry {
                    id: id("mlg"),
                    tenant_id: tenant.to_string(),
                    member_id: key.1,
                    kind: "order_paid".into(),
                    growth_delta: points,
                    points_delta: points,
                    order_id: Some(paid.order_id.clone()),
                    note: None,
                    created_at_unix_ms: now,
                });
            }
        }
        ledger_credit(
            &mut state,
            &merchant_id,
            tenant_id.as_deref(),
            &paid.order_id,
            "order_paid",
            paid.amount_cents,
        );
        let fee = rules::commission_fee(paid.amount_cents, bps);
        if fee > 0 {
            ledger_credit(
                &mut state,
                &merchant_id,
                tenant_id.as_deref(),
                &paid.order_id,
                "commission",
                -fee,
            );
        }
        order_view(&state, &paid.order_id)
    }
    async fn ship_order(&self, ship: ShipOrder) -> CommerceResult<OrderView> {
        if ship.carrier.trim().is_empty() || ship.tracking_no.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "carrier and tracking_no required".into(),
            ));
        }
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        {
            let order = state
                .orders
                .get(&ship.order_id)
                .ok_or(CommerceError::NotFound)?;
            if !rules::can_ship(&order.order.status) {
                return Err(CommerceError::Conflict("only paid orders can ship".into()));
            }
        }
        let now = now_ms();
        let items_snapshot = {
            let order = state.orders.get(&ship.order_id).unwrap();
            order.items.clone()
        };
        for item in items_snapshot {
            for view in state.products.values_mut() {
                if let Some(sku) = view.skus.iter_mut().find(|s| s.id == item.sku_id) {
                    sku.reserved = (sku.reserved - item.quantity as i64).max(0);
                    sku.version += 1;
                }
            }
            state.inventory.push(InventoryLedger {
                id: id("inv"),
                sku_id: item.sku_id,
                order_id: Some(ship.order_id.clone()),
                delta_stock: 0,
                delta_reserved: -(item.quantity as i64),
                reason: "order_ship".into(),
                actor: ship.actor.clone(),
                created_at_unix_ms: now,
            });
        }
        {
            let order = state.orders.get_mut(&ship.order_id).unwrap();
            order.order.status = rules::STATUS_SHIPPED.into();
            order.order.fulfillment_status = "shipped".into();
            order.order.shipped_at_unix_ms = Some(now);
            order.order.version += 1;
            order.shipments.push(Shipment {
                id: id("shp"),
                order_id: ship.order_id.clone(),
                carrier: ship.carrier,
                tracking_no: ship.tracking_no,
                status: "shipped".into(),
                shipped_at_unix_ms: now,
                delivered_at_unix_ms: None,
            });
            add_event(
                order,
                "order_shipped",
                Some("paid"),
                Some("shipped"),
                ship.actor.as_deref(),
                None,
            );
        }
        order_view(&state, &ship.order_id)
    }
    async fn deliver_order(&self, order_id: &str, actor: &str) -> CommerceResult<OrderView> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        {
            let order = state.orders.get(order_id).ok_or(CommerceError::NotFound)?;
            if !rules::can_deliver(&order.order.status) {
                return Err(CommerceError::Conflict(
                    "only shipped orders can complete".into(),
                ));
            }
        }
        let now = now_ms();
        let order = state.orders.get_mut(order_id).unwrap();
        order.order.status = rules::STATUS_COMPLETED.into();
        order.order.fulfillment_status = "delivered".into();
        order.order.completed_at_unix_ms = Some(now);
        order.order.version += 1;
        if let Some(shipment) = order.shipments.last_mut() {
            shipment.status = "delivered".into();
            shipment.delivered_at_unix_ms = Some(now);
        }
        add_event(
            order,
            "order_completed",
            Some("shipped"),
            Some("completed"),
            Some(actor),
            None,
        );
        Ok(order.clone())
    }
    async fn cancel_order(
        &self,
        order_id: &str,
        actor: &str,
        note: Option<&str>,
    ) -> CommerceResult<OrderView> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let items = {
            let order = state.orders.get(order_id).ok_or(CommerceError::NotFound)?;
            if !rules::can_cancel(&order.order.status) {
                return Err(CommerceError::Conflict(
                    "only unpaid orders can be cancelled; refund paid orders".into(),
                ));
            }
            order.items.clone()
        };
        let now = now_ms();
        for item in items {
            for view in state.products.values_mut() {
                if let Some(sku) = view.skus.iter_mut().find(|s| s.id == item.sku_id) {
                    sku.stock += item.quantity as i64;
                    sku.reserved = (sku.reserved - item.quantity as i64).max(0);
                    sku.version += 1;
                }
            }
            state.inventory.push(InventoryLedger {
                id: id("inv"),
                sku_id: item.sku_id.clone(),
                order_id: Some(order_id.into()),
                delta_stock: item.quantity as i64,
                delta_reserved: -(item.quantity as i64),
                reason: "order_cancel_release".into(),
                actor: Some(actor.into()),
                created_at_unix_ms: now,
            });
            if let Some(sale_id) = item.flash_sale_id.as_deref() {
                if let Some(sale) = state.flash_sales.get_mut(sale_id) {
                    if let Some(flash) = sale.items.iter_mut().find(|row| row.sku_id == item.sku_id)
                    {
                        flash.sold = (flash.sold - item.quantity).max(0);
                    }
                }
            }
        }
        let order = state.orders.get_mut(order_id).unwrap();
        order.order.status = rules::STATUS_CANCELLED.into();
        order.order.cancelled_at_unix_ms = Some(now);
        order.order.version += 1;
        add_event(
            order,
            "order_cancelled",
            Some("pending_payment"),
            Some("cancelled"),
            Some(actor),
            note,
        );
        let checkout_no = order.order.checkout_no.clone();
        let view = order.clone();
        let claim_id = state
            .claims
            .values()
            .find(|claim| claim.order_id.as_deref() == Some(order_id))
            .map(|claim| claim.id.clone());
        let others_open = state.orders.values().any(|other| {
            other.order.checkout_no == checkout_no && other.order.status != "cancelled"
        });
        if !others_open {
            if let Some(claim_id) = claim_id {
                if let Some(claim) = state.claims.get_mut(&claim_id) {
                    claim.status = "unused".into();
                    claim.order_id = None;
                    claim.used_at_unix_ms = None;
                }
            }
        }
        Ok(view)
    }
    async fn expire_pending_orders(&self, before_unix_ms: u64) -> CommerceResult<usize> {
        let ids: Vec<String> = {
            let state_handle = self.scope_state();
            let state = state_handle.lock().expect("commerce");
            state
                .orders
                .values()
                .filter(|order| {
                    order.order.status == rules::STATUS_PENDING_PAYMENT
                        && order.order.created_at_unix_ms < before_unix_ms
                })
                .map(|order| order.order.id.clone())
                .take(100)
                .collect()
        };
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
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let order = state.orders.get(order_id).ok_or(CommerceError::NotFound)?;
        let shipment_ids: std::collections::BTreeSet<&str> = order
            .shipments
            .iter()
            .map(|shipment| shipment.id.as_str())
            .collect();
        let mut rows: Vec<ShipmentEvent> = state
            .shipment_events
            .values()
            .filter(|event| shipment_ids.contains(event.shipment_id.as_str()))
            .cloned()
            .collect();
        rows.sort_by_key(|event| std::cmp::Reverse(event.occurred_at_unix_ms));
        Ok(rows)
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
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let shipment_id = state
            .orders
            .get(order_id)
            .ok_or(CommerceError::NotFound)?
            .shipments
            .iter()
            .find(|shipment| shipment_id.map(|id| id == shipment.id).unwrap_or(true))
            .map(|shipment| shipment.id.clone())
            .ok_or(CommerceError::NotFound)?;
        let now = now_ms();
        let event = ShipmentEvent {
            id: id("shev"),
            shipment_id,
            status: status.trim().to_string(),
            description: description.map(str::to_string),
            occurred_at_unix_ms,
            created_at_unix_ms: now,
        };
        state
            .shipment_events
            .insert(event.id.clone(), event.clone());
        Ok(event)
    }
}
