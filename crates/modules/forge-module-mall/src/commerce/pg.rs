//! PostgreSQL commerce store (feature `postgres`).

#![cfg(feature = "postgres")]

use async_trait::async_trait;
use forge_data_postgres::PgDatabase;
use serde_json::Value;
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

use super::*;

pub struct PgCommerceStore {
    db: PgDatabase,
}

impl PgCommerceStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub fn shared(db: PgDatabase) -> std::sync::Arc<dyn CommerceStore> {
        std::sync::Arc::new(Self::new(db))
    }

    fn pool(&self) -> &sqlx::PgPool {
        self.db.pool()
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn id(prefix: &str) -> String {
    format!("{prefix}_{}", Uuid::new_v4().simple())
}

fn map_err(err: sqlx::Error) -> CommerceError {
    CommerceError::Storage(err.to_string())
}

fn day_key(now_ms: i64) -> String {
    let date = time::OffsetDateTime::from_unix_timestamp(now_ms / 1000)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

fn level_from(row: &sqlx::postgres::PgRow) -> MemberLevel {
    MemberLevel {
        id: row.get("id"),
        name: row.get("name"),
        min_growth: row.get("min_growth"),
        discount_bps: row.get("discount_bps"),
        status: row.get("status"),
        tenant_id: row.get("tenant_id"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

async fn resolve_level(
    pool: &sqlx::PgPool,
    tenant_id: &str,
    growth: i64,
) -> CommerceResult<Option<MemberLevel>> {
    let row = sqlx::query(
        "SELECT * FROM mall_member_level
         WHERE status='active' AND min_growth <= $1
           AND (tenant_id=$2 OR tenant_id IS NULL)
         ORDER BY min_growth DESC
         LIMIT 1",
    )
    .bind(growth)
    .bind(tenant_id)
    .fetch_optional(pool)
    .await
    .map_err(map_err)?;
    Ok(row.as_ref().map(level_from))
}

async fn ensure_account(
    pool: &sqlx::PgPool,
    tenant_id: &str,
    member_id: &str,
) -> CommerceResult<MemberAccount> {
    sqlx::query(
        "INSERT INTO mall_member_account (tenant_id, member_id)
         VALUES ($1,$2) ON CONFLICT (tenant_id, member_id) DO NOTHING",
    )
    .bind(tenant_id)
    .bind(member_id)
    .execute(pool)
    .await
    .map_err(map_err)?;
    let row = sqlx::query("SELECT * FROM mall_member_account WHERE tenant_id=$1 AND member_id=$2")
        .bind(tenant_id)
        .bind(member_id)
        .fetch_one(pool)
        .await
        .map_err(map_err)?;
    Ok(MemberAccount {
        tenant_id: row.get("tenant_id"),
        member_id: row.get("member_id"),
        level_id: row.get("level_id"),
        growth: row.get("growth"),
        points: row.get("points"),
        version: row.get::<i64, _>("version") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    })
}

fn flash_item_from(row: &sqlx::postgres::PgRow) -> FlashSaleItem {
    FlashSaleItem {
        id: row.get("id"),
        sale_id: row.get("sale_id"),
        sku_id: row.get("sku_id"),
        price_cents: row.get("price_cents"),
        quota: row.get("quota"),
        sold: row.get("sold"),
        limit_per_member: row.get("limit_per_member"),
    }
}

fn full_reduction_from(row: &sqlx::postgres::PgRow) -> FullReduction {
    FullReduction {
        id: row.get("id"),
        name: row.get("name"),
        threshold_cents: row.get("threshold_cents"),
        discount_cents: row.get("discount_cents"),
        currency: row.get("currency"),
        starts_at_unix_ms: row.get::<i64, _>("starts_at_unix_ms") as u64,
        ends_at_unix_ms: row.get::<i64, _>("ends_at_unix_ms") as u64,
        status: row.get("status"),
        tenant_id: row.get("tenant_id"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn brand_from(row: &sqlx::postgres::PgRow) -> Brand {
    Brand {
        id: row.get("id"),
        name: row.get("name"),
        logo_url: row.get("logo_url"),
        sort: row.get("sort"),
        status: row.get("status"),
        tenant_id: row.get("tenant_id"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn freight_from(row: &sqlx::postgres::PgRow) -> FreightTemplate {
    FreightTemplate {
        id: row.get("id"),
        name: row.get("name"),
        base_cents: row.get("base_cents"),
        free_over_cents: row.get("free_over_cents"),
        status: row.get("status"),
        tenant_id: row.get("tenant_id"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn merchant_from(row: &sqlx::postgres::PgRow) -> Merchant {
    Merchant {
        id: row.get("id"),
        name: row.get("name"),
        status: row.get("status"),
        contact_name: row.get("contact_name"),
        contact_phone: row.get("contact_phone"),
        commission_bps: row.get("commission_bps"),
        currency: row.get("currency"),
        tenant_id: row.get("tenant_id"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn category_from(row: &sqlx::postgres::PgRow) -> Category {
    Category {
        id: row.get("id"),
        parent_id: row.get("parent_id"),
        name: row.get("name"),
        sort: row.get("sort"),
        status: row.get("status"),
        tenant_id: row.get("tenant_id"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn product_from(row: &sqlx::postgres::PgRow) -> Product {
    Product {
        id: row.get("id"),
        merchant_id: row.get("merchant_id"),
        category_id: row.get("category_id"),
        brand_id: row.get("brand_id"),
        freight_template_id: row.get("freight_template_id"),
        title: row.get("title"),
        subtitle: row.get("subtitle"),
        description: row.get("description"),
        images: serde_json::from_value(row.get::<Value, _>("images")).unwrap_or_default(),
        status: row.get("status"),
        sort: row.get("sort"),
        sales: row.get("sales"),
        tax_bps: row.get("tax_bps"),
        tenant_id: row.get("tenant_id"),
        deleted: row.get("deleted"),
        version: row.get::<i64, _>("version") as u64,
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn sku_from(row: &sqlx::postgres::PgRow) -> Sku {
    Sku {
        id: row.get("id"),
        product_id: row.get("product_id"),
        merchant_id: row.get("merchant_id"),
        code: row.get("code"),
        spec: row.get("spec"),
        price_cents: row.get("price_cents"),
        compare_at_cents: row.get("compare_at_cents"),
        cost_cents: row.get("cost_cents"),
        stock: row.get("stock"),
        reserved: row.get("reserved"),
        status: row.get("status"),
        version: row.get::<i64, _>("version") as u64,
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn order_from(row: &sqlx::postgres::PgRow) -> Order {
    Order {
        id: row.get("id"),
        order_no: row.get("order_no"),
        checkout_no: row.get("checkout_no"),
        merchant_id: row.get("merchant_id"),
        buyer_id: row.get("buyer_id"),
        status: row.get("status"),
        payment_status: row.get("payment_status"),
        fulfillment_status: row.get("fulfillment_status"),
        total_cents: row.get("total_cents"),
        discount_cents: row.get("discount_cents"),
        member_discount_cents: row.get("member_discount_cents"),
        points_discount_cents: row.get("points_discount_cents"),
        shipping_cents: row.get("shipping_cents"),
        tax_cents: row.get("tax_cents"),
        currency: row.get("currency"),
        payable_cents: row.get("payable_cents"),
        paid_cents: row.get("paid_cents"),
        refunded_cents: row.get("refunded_cents"),
        address: row.get("address"),
        remark: row.get("remark"),
        tenant_id: row.get("tenant_id"),
        version: row.get::<i64, _>("version") as u64,
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        paid_at_unix_ms: row
            .get::<Option<i64>, _>("paid_at_unix_ms")
            .map(|v| v as u64),
        shipped_at_unix_ms: row
            .get::<Option<i64>, _>("shipped_at_unix_ms")
            .map(|v| v as u64),
        completed_at_unix_ms: row
            .get::<Option<i64>, _>("completed_at_unix_ms")
            .map(|v| v as u64),
        cancelled_at_unix_ms: row
            .get::<Option<i64>, _>("cancelled_at_unix_ms")
            .map(|v| v as u64),
    }
}

fn item_from(row: &sqlx::postgres::PgRow) -> OrderItem {
    OrderItem {
        id: row.get("id"),
        order_id: row.get("order_id"),
        product_id: row.get("product_id"),
        sku_id: row.get("sku_id"),
        product_title: row.get("product_title"),
        sku_code: row.get("sku_code"),
        spec: row.get("spec"),
        unit_price_cents: row.get("unit_price_cents"),
        quantity: row.get("quantity"),
        total_cents: row.get("total_cents"),
        tax_cents: row.get("tax_cents"),
        flash_sale_id: row.get("flash_sale_id"),
        refunded_quantity: row.get("refunded_quantity"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
    }
}

fn event_from(row: &sqlx::postgres::PgRow) -> OrderEvent {
    OrderEvent {
        id: row.get("id"),
        order_id: row.get("order_id"),
        event: row.get("event"),
        from_status: row.get("from_status"),
        to_status: row.get("to_status"),
        actor: row.get("actor"),
        note: row.get("note"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
    }
}

fn payment_from(row: &sqlx::postgres::PgRow) -> PaymentRecord {
    PaymentRecord {
        id: row.get("id"),
        order_id: row.get("order_id"),
        provider: row.get("provider"),
        channel: row.get("channel"),
        amount_cents: row.get("amount_cents"),
        status: row.get("status"),
        external_no: row.get("external_no"),
        gateway_attempt_id: row.get("gateway_attempt_id"),
        paid_at_unix_ms: row.get::<i64, _>("paid_at_unix_ms") as u64,
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
    }
}

fn shipment_from(row: &sqlx::postgres::PgRow) -> Shipment {
    Shipment {
        id: row.get("id"),
        order_id: row.get("order_id"),
        carrier: row.get("carrier"),
        tracking_no: row.get("tracking_no"),
        status: row.get("status"),
        shipped_at_unix_ms: row.get::<i64, _>("shipped_at_unix_ms") as u64,
        delivered_at_unix_ms: row
            .get::<Option<i64>, _>("delivered_at_unix_ms")
            .map(|v| v as u64),
    }
}

fn refund_from(row: &sqlx::postgres::PgRow) -> Refund {
    Refund {
        id: row.get("id"),
        order_id: row.get("order_id"),
        order_item_id: row.get("order_item_id"),
        amount_cents: row.get("amount_cents"),
        currency: row.get("currency"),
        quantity: row.get("quantity"),
        reason: row.get("reason"),
        status: row.get("status"),
        operator: row.get("operator"),
        note: row.get("note"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        decided_at_unix_ms: row
            .get::<Option<i64>, _>("decided_at_unix_ms")
            .map(|v| v as u64),
    }
}

fn ledger_from(row: &sqlx::postgres::PgRow) -> MerchantLedgerEntry {
    MerchantLedgerEntry {
        id: row.get("id"),
        merchant_id: row.get("merchant_id"),
        tenant_id: row.get("tenant_id"),
        order_id: row.get("order_id"),
        kind: row.get("kind"),
        amount_cents: row.get("amount_cents"),
        settled: row.get("settled"),
        settlement_id: row.get("settlement_id"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
    }
}

fn settlement_from(row: &sqlx::postgres::PgRow) -> Settlement {
    Settlement {
        id: row.get("id"),
        merchant_id: row.get("merchant_id"),
        tenant_id: row.get("tenant_id"),
        period_start: row.get("period_start"),
        period_end: row.get("period_end"),
        gross_cents: row.get("gross_cents"),
        commission_cents: row.get("commission_cents"),
        refund_cents: row.get("refund_cents"),
        net_cents: row.get("net_cents"),
        status: row.get("status"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        paid_at_unix_ms: row
            .get::<Option<i64>, _>("paid_at_unix_ms")
            .map(|v| v as u64),
    }
}

fn coupon_from(row: &sqlx::postgres::PgRow) -> Coupon {
    Coupon {
        id: row.get("id"),
        code: row.get("code"),
        name: row.get("name"),
        kind: row.get("kind"),
        value: row.get("value"),
        min_spend_cents: row.get("min_spend_cents"),
        max_discount_cents: row.get("max_discount_cents"),
        starts_at_unix_ms: row.get::<i64, _>("starts_at_unix_ms") as u64,
        ends_at_unix_ms: row.get::<i64, _>("ends_at_unix_ms") as u64,
        total_quota: row.get("total_quota"),
        per_member_limit: row.get("per_member_limit"),
        used_count: row.get("used_count"),
        status: row.get("status"),
        currency: row.get("currency"),
        tenant_id: row.get("tenant_id"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn return_from(row: &sqlx::postgres::PgRow) -> ReturnRequest {
    ReturnRequest {
        id: row.get("id"),
        order_id: row.get("order_id"),
        order_item_id: row.get("order_item_id"),
        tenant_id: row.get("tenant_id"),
        member_id: row.get("member_id"),
        quantity: row.get("quantity"),
        reason: row.get("reason"),
        status: row.get("status"),
        inspection_note: row.get("inspection_note"),
        refund_id: row.get("refund_id"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn shipment_event_from(row: &sqlx::postgres::PgRow) -> ShipmentEvent {
    ShipmentEvent {
        id: row.get("id"),
        shipment_id: row.get("shipment_id"),
        status: row.get("status"),
        description: row.get("description"),
        occurred_at_unix_ms: row.get::<i64, _>("occurred_at_unix_ms") as u64,
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
    }
}

fn review_from(row: &sqlx::postgres::PgRow) -> Review {
    Review {
        id: row.get("id"),
        product_id: row.get("product_id"),
        order_item_id: row.get("order_item_id"),
        tenant_id: row.get("tenant_id"),
        member_id: row.get("member_id"),
        rating: row.get("rating"),
        content: row.get("content"),
        images: serde_json::from_value(row.get::<Value, _>("images")).unwrap_or_default(),
        status: row.get("status"),
        reply: row.get("reply"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn invoice_from(row: &sqlx::postgres::PgRow) -> InvoiceRequest {
    InvoiceRequest {
        id: row.get("id"),
        order_id: row.get("order_id"),
        tenant_id: row.get("tenant_id"),
        member_id: row.get("member_id"),
        kind: row.get("kind"),
        title: row.get("title"),
        tax_no: row.get("tax_no"),
        email: row.get("email"),
        status: row.get("status"),
        invoice_url: row.get("invoice_url"),
        note: row.get("note"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn cart_view_from(row: &sqlx::postgres::PgRow) -> CartItemView {
    let sku_status: String = row.get("sku_status");
    let product_status: String = row.get("product_status");
    let product_deleted: bool = row.get("product_deleted");
    let merchant_status: String = row.get("merchant_status");
    let stock: i64 = row.get("stock");
    let quantity: i32 = row.get("quantity");
    CartItemView {
        id: row.get("id"),
        sku_id: row.get("sku_id"),
        product_id: row.get("product_id"),
        product_title: row.get("product_title"),
        sku_code: row.get("sku_code"),
        spec: row.get("spec"),
        price_cents: row.get("price_cents"),
        stock,
        quantity,
        selected: row.get("selected"),
        available: !product_deleted
            && product_status == "on_sale"
            && sku_status == "active"
            && merchant_status == "active"
            && stock >= quantity as i64,
    }
}

async fn load_order_view(
    tx: &mut Transaction<'_, Postgres>,
    order: Order,
) -> CommerceResult<OrderView> {
    let items =
        sqlx::query("SELECT * FROM mall_order_item WHERE order_id=$1 ORDER BY created_at_unix_ms")
            .bind(&order.id)
            .fetch_all(&mut **tx)
            .await
            .map_err(map_err)?
            .iter()
            .map(item_from)
            .collect();
    let events =
        sqlx::query("SELECT * FROM mall_order_event WHERE order_id=$1 ORDER BY created_at_unix_ms")
            .bind(&order.id)
            .fetch_all(&mut **tx)
            .await
            .map_err(map_err)?
            .iter()
            .map(event_from)
            .collect();
    let payments = sqlx::query(
        "SELECT * FROM mall_order_payment WHERE order_id=$1 ORDER BY created_at_unix_ms",
    )
    .bind(&order.id)
    .fetch_all(&mut **tx)
    .await
    .map_err(map_err)?
    .iter()
    .map(payment_from)
    .collect();
    let shipments =
        sqlx::query("SELECT * FROM mall_shipment WHERE order_id=$1 ORDER BY shipped_at_unix_ms")
            .bind(&order.id)
            .fetch_all(&mut **tx)
            .await
            .map_err(map_err)?
            .iter()
            .map(shipment_from)
            .collect();
    let refunds =
        sqlx::query("SELECT * FROM mall_refund WHERE order_id=$1 ORDER BY created_at_unix_ms")
            .bind(&order.id)
            .fetch_all(&mut **tx)
            .await
            .map_err(map_err)?
            .iter()
            .map(refund_from)
            .collect();
    Ok(OrderView {
        order,
        items,
        events,
        payments,
        shipments,
        refunds,
    })
}

async fn load_order_by_id(
    tx: &mut Transaction<'_, Postgres>,
    order_id: &str,
) -> CommerceResult<OrderView> {
    let row = sqlx::query("SELECT * FROM mall_order WHERE id=$1")
        .bind(order_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
    load_order_view(tx, order_from(&row)).await
}

async fn insert_event(
    tx: &mut Transaction<'_, Postgres>,
    order_id: &str,
    event: &str,
    from: Option<&str>,
    to: Option<&str>,
    actor: Option<&str>,
    note: Option<&str>,
) -> CommerceResult<()> {
    sqlx::query(
        "INSERT INTO mall_order_event
         (id, order_id, event, from_status, to_status, actor, note, created_at_unix_ms)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(id("evt"))
    .bind(order_id)
    .bind(event)
    .bind(from)
    .bind(to)
    .bind(actor)
    .bind(note)
    .bind(now_ms())
    .execute(&mut **tx)
    .await
    .map_err(map_err)?;
    Ok(())
}

async fn insert_ledger(
    tx: &mut Transaction<'_, Postgres>,
    merchant_id: &str,
    tenant_id: Option<&str>,
    order_id: &str,
    kind: &str,
    amount: Money,
    created_at: i64,
) -> CommerceResult<()> {
    sqlx::query(
        "INSERT INTO mall_merchant_ledger
         (id, merchant_id, tenant_id, order_id, kind, amount_cents, settled, settlement_id, created_at_unix_ms)
         VALUES ($1,$2,$3,$4,$5,$6,FALSE,NULL,$7)",
    )
    .bind(id("led"))
    .bind(merchant_id)
    .bind(tenant_id)
    .bind(order_id)
    .bind(kind)
    .bind(amount)
    .bind(created_at)
    .execute(&mut **tx)
    .await
    .map_err(map_err)?;
    Ok(())
}

#[async_trait]
impl CommerceStore for PgCommerceStore {
    async fn ensure_defaults(&self) -> CommerceResult<()> {
        let now = now_ms();
        sqlx::query(
            "INSERT INTO mall_merchant (id,name,status,commission_bps,created_at_unix_ms,updated_at_unix_ms)
             VALUES ('default','Default merchant','active',0,$1,$1)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        sqlx::query(
            "INSERT INTO mall_category (id,name,sort,status,created_at_unix_ms,updated_at_unix_ms)
             VALUES ('default','Default',0,'active',$1,$1)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        Ok(())
    }

    async fn list_merchants(&self) -> CommerceResult<Vec<Merchant>> {
        let rows = sqlx::query("SELECT * FROM mall_merchant ORDER BY name ASC, id ASC")
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        Ok(rows.iter().map(merchant_from).collect())
    }

    async fn get_merchant(&self, merchant_id: &str) -> CommerceResult<Option<Merchant>> {
        let row = sqlx::query("SELECT * FROM mall_merchant WHERE id=$1")
            .bind(merchant_id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?;
        Ok(row.as_ref().map(merchant_from))
    }

    async fn upsert_merchant(&self, mut merchant: Merchant) -> CommerceResult<Merchant> {
        if merchant.id.trim().is_empty() {
            merchant.id = id("mch");
        }
        if merchant.name.trim().is_empty() {
            return Err(CommerceError::Invalid("merchant name required".into()));
        }
        if !(0..=10_000).contains(&merchant.commission_bps) {
            return Err(CommerceError::Invalid(
                "commission_bps must be 0..=10000".into(),
            ));
        }
        merchant.currency = validate_currency(&merchant.currency)?;
        if !matches!(merchant.status.as_str(), "active" | "suspended" | "closed") {
            return Err(CommerceError::Invalid("invalid merchant status".into()));
        }
        merchant.currency = validate_currency(&merchant.currency)?;
        let existing_currency: Option<String> =
            sqlx::query("SELECT currency FROM mall_merchant WHERE id=$1")
                .bind(&merchant.id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_err)?
                .map(|row| row.get("currency"));
        if existing_currency
            .as_deref()
            .is_some_and(|current| current != merchant.currency)
        {
            let products: i64 =
                sqlx::query("SELECT COUNT(*)::bigint FROM mall_product WHERE merchant_id=$1")
                    .bind(&merchant.id)
                    .fetch_one(self.pool())
                    .await
                    .map_err(map_err)?
                    .get(0);
            if products > 0 {
                return Err(CommerceError::Conflict(
                    "merchant currency is locked by existing products".into(),
                ));
            }
        }
        let now = now_ms();
        sqlx::query(
            "INSERT INTO mall_merchant
             (id,name,status,contact_name,contact_phone,commission_bps,currency,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$9)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, status=EXCLUDED.status,
               contact_name=EXCLUDED.contact_name, contact_phone=EXCLUDED.contact_phone,
               commission_bps=EXCLUDED.commission_bps, currency=EXCLUDED.currency,
               tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&merchant.id)
        .bind(merchant.name.trim())
        .bind(&merchant.status)
        .bind(&merchant.contact_name)
        .bind(&merchant.contact_phone)
        .bind(merchant.commission_bps)
        .bind(&merchant.currency)
        .bind(&merchant.tenant_id)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        self.get_merchant(&merchant.id)
            .await?
            .ok_or(CommerceError::NotFound)
    }

    async fn list_flash_sales(&self) -> CommerceResult<Vec<FlashSale>> {
        let rows = sqlx::query("SELECT * FROM mall_flash_sale ORDER BY created_at_unix_ms DESC")
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let items =
                sqlx::query("SELECT * FROM mall_flash_item WHERE sale_id=$1 ORDER BY sku_id")
                    .bind(row.get::<String, _>("id"))
                    .fetch_all(self.pool())
                    .await
                    .map_err(map_err)?;
            out.push(FlashSale {
                id: row.get("id"),
                name: row.get("name"),
                starts_at_unix_ms: row.get::<i64, _>("starts_at_unix_ms") as u64,
                ends_at_unix_ms: row.get::<i64, _>("ends_at_unix_ms") as u64,
                status: row.get("status"),
                tenant_id: row.get("tenant_id"),
                created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
                updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
                items: items.iter().map(flash_item_from).collect(),
            });
        }
        Ok(out)
    }

    async fn upsert_flash_sale(
        &self,
        mut sale: FlashSale,
        items: Vec<FlashSaleItem>,
    ) -> CommerceResult<FlashSale> {
        sale.name = sale.name.trim().to_string();
        if sale.name.is_empty() {
            return Err(CommerceError::Invalid("flash sale name required".into()));
        }
        if !matches!(sale.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid flash sale status".into()));
        }
        if sale.ends_at_unix_ms != 0 && sale.ends_at_unix_ms <= sale.starts_at_unix_ms {
            return Err(CommerceError::Invalid("invalid flash sale window".into()));
        }
        if items.is_empty() {
            return Err(CommerceError::Invalid("flash sale needs items".into()));
        }
        let now = now_ms();
        if sale.id.is_empty() {
            sale.id = id("flash");
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let existing = sqlx::query("SELECT created_at_unix_ms FROM mall_flash_sale WHERE id=$1")
            .bind(&sale.id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?;
        let created = existing
            .as_ref()
            .map(|row| row.get::<i64, _>("created_at_unix_ms"))
            .unwrap_or(now);
        let existing_items =
            sqlx::query("SELECT sku_id, sold FROM mall_flash_item WHERE sale_id=$1")
                .bind(&sale.id)
                .fetch_all(&mut *tx)
                .await
                .map_err(map_err)?;
        let sold_by_sku: std::collections::BTreeMap<String, i32> = existing_items
            .iter()
            .map(|row| (row.get("sku_id"), row.get("sold")))
            .collect();
        sqlx::query(
            "INSERT INTO mall_flash_sale
             (id,name,starts_at_unix_ms,ends_at_unix_ms,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, starts_at_unix_ms=EXCLUDED.starts_at_unix_ms,
               ends_at_unix_ms=EXCLUDED.ends_at_unix_ms, status=EXCLUDED.status,
               tenant_id=EXCLUDED.tenant_id, updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&sale.id)
        .bind(&sale.name)
        .bind(sale.starts_at_unix_ms as i64)
        .bind(sale.ends_at_unix_ms as i64)
        .bind(&sale.status)
        .bind(&sale.tenant_id)
        .bind(created)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query("DELETE FROM mall_flash_item WHERE sale_id=$1")
            .bind(&sale.id)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        let mut seen = std::collections::BTreeSet::new();
        let mut rows = Vec::with_capacity(items.len());
        for mut item in items {
            if !seen.insert(item.sku_id.clone()) {
                return Err(CommerceError::Conflict(
                    "duplicate sku in flash sale".into(),
                ));
            }
            let exists = sqlx::query("SELECT 1 FROM mall_sku WHERE id=$1")
                .bind(&item.sku_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .is_some();
            if !exists {
                return Err(CommerceError::Invalid("unknown sku".into()));
            }
            if item.price_cents < 0 || item.quota < 0 || item.limit_per_member <= 0 {
                return Err(CommerceError::Invalid("invalid flash item".into()));
            }
            let sold = sold_by_sku.get(&item.sku_id).copied().unwrap_or(0);
            if sold > item.quota {
                return Err(CommerceError::Conflict(
                    "flash quota is below sold quantity".into(),
                ));
            }
            if item.id.is_empty() {
                item.id = id("fli");
            }
            item.sale_id = sale.id.clone();
            item.sold = sold;
            sqlx::query(
                "INSERT INTO mall_flash_item
                 (id,sale_id,sku_id,price_cents,quota,sold,limit_per_member)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)",
            )
            .bind(&item.id)
            .bind(&item.sale_id)
            .bind(&item.sku_id)
            .bind(item.price_cents)
            .bind(item.quota)
            .bind(item.sold)
            .bind(item.limit_per_member)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            rows.push(item);
        }
        tx.commit().await.map_err(map_err)?;
        sale.items = rows;
        sale.created_at_unix_ms = created as u64;
        sale.updated_at_unix_ms = now as u64;
        Ok(sale)
    }

    async fn list_full_reductions(&self) -> CommerceResult<Vec<FullReduction>> {
        let rows =
            sqlx::query("SELECT * FROM mall_full_reduction ORDER BY created_at_unix_ms DESC")
                .fetch_all(self.pool())
                .await
                .map_err(map_err)?;
        Ok(rows.iter().map(full_reduction_from).collect())
    }

    async fn upsert_full_reduction(
        &self,
        mut reduction: FullReduction,
    ) -> CommerceResult<FullReduction> {
        reduction.name = reduction.name.trim().to_string();
        if reduction.name.is_empty() {
            return Err(CommerceError::Invalid("reduction name required".into()));
        }
        if reduction.threshold_cents <= 0 || reduction.discount_cents <= 0 {
            return Err(CommerceError::Invalid(
                "reduction amounts must be > 0".into(),
            ));
        }
        if !matches!(reduction.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid reduction status".into()));
        }
        if reduction.ends_at_unix_ms != 0
            && reduction.ends_at_unix_ms <= reduction.starts_at_unix_ms
        {
            return Err(CommerceError::Invalid("invalid reduction window".into()));
        }
        reduction.currency = validate_currency(&reduction.currency)?;
        let now = now_ms();
        if reduction.id.is_empty() {
            reduction.id = id("full");
        }
        let existing =
            sqlx::query("SELECT created_at_unix_ms FROM mall_full_reduction WHERE id=$1")
                .bind(&reduction.id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_err)?;
        let created = existing
            .as_ref()
            .map(|row| row.get::<i64, _>("created_at_unix_ms"))
            .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_full_reduction
             (id,name,threshold_cents,discount_cents,currency,starts_at_unix_ms,ends_at_unix_ms,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, threshold_cents=EXCLUDED.threshold_cents,
               discount_cents=EXCLUDED.discount_cents, currency=EXCLUDED.currency,
               starts_at_unix_ms=EXCLUDED.starts_at_unix_ms,
               ends_at_unix_ms=EXCLUDED.ends_at_unix_ms, status=EXCLUDED.status,
               tenant_id=EXCLUDED.tenant_id, updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&reduction.id)
        .bind(&reduction.name)
        .bind(reduction.threshold_cents)
        .bind(reduction.discount_cents)
        .bind(&reduction.currency)
        .bind(reduction.starts_at_unix_ms as i64)
        .bind(reduction.ends_at_unix_ms as i64)
        .bind(&reduction.status)
        .bind(&reduction.tenant_id)
        .bind(created)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("reduction name already exists".into())
            }
            other => map_err(other),
        })?;
        let row = sqlx::query("SELECT * FROM mall_full_reduction WHERE id=$1")
            .bind(&reduction.id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(full_reduction_from(&row))
    }

    async fn list_member_levels(&self) -> CommerceResult<Vec<MemberLevel>> {
        let rows = sqlx::query("SELECT * FROM mall_member_level ORDER BY min_growth ASC, name ASC")
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        Ok(rows.iter().map(level_from).collect())
    }

    async fn upsert_member_level(&self, mut level: MemberLevel) -> CommerceResult<MemberLevel> {
        level.name = level.name.trim().to_string();
        if level.name.is_empty() {
            return Err(CommerceError::Invalid("level name required".into()));
        }
        if !(0..=10_000).contains(&level.discount_bps) {
            return Err(CommerceError::Invalid(
                "discount_bps must be 0..=10000".into(),
            ));
        }
        if !matches!(level.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid level status".into()));
        }
        let now = now_ms();
        if level.id.is_empty() {
            level.id = id("lvl");
        }
        let existing = sqlx::query("SELECT created_at_unix_ms FROM mall_member_level WHERE id=$1")
            .bind(&level.id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?;
        let created = existing
            .as_ref()
            .map(|row| row.get::<i64, _>("created_at_unix_ms"))
            .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_member_level
             (id,name,min_growth,discount_bps,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, min_growth=EXCLUDED.min_growth,
               discount_bps=EXCLUDED.discount_bps, status=EXCLUDED.status,
               tenant_id=EXCLUDED.tenant_id, updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&level.id)
        .bind(&level.name)
        .bind(level.min_growth)
        .bind(level.discount_bps)
        .bind(&level.status)
        .bind(&level.tenant_id)
        .bind(created)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("level name already exists".into())
            }
            other => map_err(other),
        })?;
        let row = sqlx::query("SELECT * FROM mall_member_level WHERE id=$1")
            .bind(&level.id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(level_from(&row))
    }

    async fn member_account(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<MemberAccountView> {
        let account = ensure_account(self.pool(), tenant_id, member_id).await?;
        let level = resolve_level(self.pool(), tenant_id, account.growth).await?;
        Ok(MemberAccountView { account, level })
    }

    async fn list_member_accounts(
        &self,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Vec<MemberAccountView>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_member_account
             WHERE ($1::text IS NULL OR tenant_id=$1)
             ORDER BY updated_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let account = MemberAccount {
                tenant_id: row.get("tenant_id"),
                member_id: row.get("member_id"),
                level_id: row.get("level_id"),
                growth: row.get("growth"),
                points: row.get("points"),
                version: row.get::<i64, _>("version") as u64,
                updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
            };
            let level = resolve_level(self.pool(), &account.tenant_id, account.growth).await?;
            out.push(MemberAccountView { account, level });
        }
        Ok(out)
    }

    async fn member_ledger(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<Vec<MemberLedgerEntry>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_member_ledger
             WHERE tenant_id=$1 AND member_id=$2
             ORDER BY created_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows
            .iter()
            .map(|row| MemberLedgerEntry {
                id: row.get("id"),
                tenant_id: row.get("tenant_id"),
                member_id: row.get("member_id"),
                kind: row.get("kind"),
                growth_delta: row.get("growth_delta"),
                points_delta: row.get("points_delta"),
                order_id: row.get("order_id"),
                note: row.get("note"),
                created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
            })
            .collect())
    }

    async fn sign_in(&self, tenant_id: &str, member_id: &str) -> CommerceResult<SigninResult> {
        let now = now_ms();
        let today = day_key(now);
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let since = day_key(now - 30 * 86_400_000);
        let rows = sqlx::query(
            "SELECT day FROM mall_signin_log
             WHERE tenant_id=$1 AND member_id=$2 AND day >= $3",
        )
        .bind(tenant_id)
        .bind(member_id)
        .bind(&since)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        let days: std::collections::BTreeSet<String> =
            rows.iter().map(|row| row.get("day")).collect();
        if days.contains(&today) {
            return Err(CommerceError::Conflict("already signed in today".into()));
        }
        let mut streak = 1i64;
        for offset in 1..=30 {
            let day = day_key(now - offset * 86_400_000);
            if days.contains(&day) {
                streak += 1;
            } else {
                break;
            }
        }
        let points = 5 + streak.min(7);
        sqlx::query(
            "INSERT INTO mall_signin_log
             (id,tenant_id,member_id,day,points,created_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6)",
        )
        .bind(id("sign"))
        .bind(tenant_id)
        .bind(member_id)
        .bind(&today)
        .bind(points)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("already signed in today".into())
            }
            other => map_err(other),
        })?;
        sqlx::query(
            "INSERT INTO mall_member_account (tenant_id, member_id)
             VALUES ($1,$2) ON CONFLICT (tenant_id, member_id) DO NOTHING",
        )
        .bind(tenant_id)
        .bind(member_id)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query(
            "UPDATE mall_member_account
             SET points=points+$3, version=version+1, updated_at_unix_ms=$4
             WHERE tenant_id=$1 AND member_id=$2",
        )
        .bind(tenant_id)
        .bind(member_id)
        .bind(points)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query(
            "INSERT INTO mall_member_ledger
             (id,tenant_id,member_id,kind,growth_delta,points_delta,order_id,note,created_at_unix_ms)
             VALUES ($1,$2,$3,'signin',0,$4,NULL,$5,$6)",
        )
        .bind(id("mlg"))
        .bind(tenant_id)
        .bind(member_id)
        .bind(points)
        .bind(format!("streak {streak}"))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        let account = self.member_account(tenant_id, member_id).await?;
        Ok(SigninResult {
            points_awarded: points,
            streak,
            account,
        })
    }

    async fn list_brands(&self) -> CommerceResult<Vec<Brand>> {
        let rows = sqlx::query("SELECT * FROM mall_brand ORDER BY sort ASC, name ASC")
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        Ok(rows.iter().map(brand_from).collect())
    }

    async fn upsert_brand(&self, mut brand: Brand) -> CommerceResult<Brand> {
        brand.name = brand.name.trim().to_string();
        if brand.name.is_empty() {
            return Err(CommerceError::Invalid("brand name required".into()));
        }
        if !matches!(brand.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid brand status".into()));
        }
        let now = now_ms();
        if brand.id.is_empty() {
            brand.id = id("brd");
        }
        let existing = sqlx::query("SELECT created_at_unix_ms FROM mall_brand WHERE id=$1")
            .bind(&brand.id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?;
        let created = existing
            .as_ref()
            .map(|row| row.get::<i64, _>("created_at_unix_ms"))
            .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_brand
             (id,name,logo_url,sort,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, logo_url=EXCLUDED.logo_url, sort=EXCLUDED.sort,
               status=EXCLUDED.status, tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&brand.id)
        .bind(&brand.name)
        .bind(&brand.logo_url)
        .bind(brand.sort)
        .bind(&brand.status)
        .bind(&brand.tenant_id)
        .bind(created)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("brand name already exists".into())
            }
            other => map_err(other),
        })?;
        let row = sqlx::query("SELECT * FROM mall_brand WHERE id=$1")
            .bind(&brand.id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(brand_from(&row))
    }

    async fn list_freight_templates(&self) -> CommerceResult<Vec<FreightTemplate>> {
        let rows = sqlx::query("SELECT * FROM mall_freight_template ORDER BY name ASC")
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        Ok(rows.iter().map(freight_from).collect())
    }

    async fn upsert_freight_template(
        &self,
        mut template: FreightTemplate,
    ) -> CommerceResult<FreightTemplate> {
        template.name = template.name.trim().to_string();
        if template.name.is_empty() {
            return Err(CommerceError::Invalid(
                "freight template name required".into(),
            ));
        }
        if template.base_cents < 0 || template.free_over_cents < 0 {
            return Err(CommerceError::Invalid(
                "freight amounts must be >= 0".into(),
            ));
        }
        if !matches!(template.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid freight status".into()));
        }
        let now = now_ms();
        if template.id.is_empty() {
            template.id = id("frt");
        }
        let existing =
            sqlx::query("SELECT created_at_unix_ms FROM mall_freight_template WHERE id=$1")
                .bind(&template.id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_err)?;
        let created = existing
            .as_ref()
            .map(|row| row.get::<i64, _>("created_at_unix_ms"))
            .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_freight_template
             (id,name,base_cents,free_over_cents,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, base_cents=EXCLUDED.base_cents,
               free_over_cents=EXCLUDED.free_over_cents, status=EXCLUDED.status,
               tenant_id=EXCLUDED.tenant_id, updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&template.id)
        .bind(&template.name)
        .bind(template.base_cents)
        .bind(template.free_over_cents)
        .bind(&template.status)
        .bind(&template.tenant_id)
        .bind(created)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("freight template name already exists".into())
            }
            other => map_err(other),
        })?;
        let row = sqlx::query("SELECT * FROM mall_freight_template WHERE id=$1")
            .bind(&template.id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(freight_from(&row))
    }

    async fn list_categories(&self) -> CommerceResult<Vec<Category>> {
        let rows = sqlx::query("SELECT * FROM mall_category ORDER BY sort ASC, name ASC")
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        Ok(rows.iter().map(category_from).collect())
    }

    async fn upsert_category(&self, mut category: Category) -> CommerceResult<Category> {
        if category.id.trim().is_empty() {
            category.id = id("cat");
        }
        if category.name.trim().is_empty() {
            return Err(CommerceError::Invalid("category name required".into()));
        }
        if !matches!(category.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid category status".into()));
        }
        let now = now_ms();
        sqlx::query(
            "INSERT INTO mall_category
             (id,parent_id,name,sort,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$7)
             ON CONFLICT (id) DO UPDATE SET
               parent_id=EXCLUDED.parent_id, name=EXCLUDED.name, sort=EXCLUDED.sort,
               status=EXCLUDED.status, tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&category.id)
        .bind(&category.parent_id)
        .bind(category.name.trim())
        .bind(category.sort)
        .bind(&category.status)
        .bind(&category.tenant_id)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_category WHERE id=$1")
            .bind(&category.id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(category_from(&row))
    }

    async fn list_products(&self, filter: ProductFilter) -> CommerceResult<Vec<ProductView>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_product
             WHERE deleted = FALSE
               AND ($1::text IS NULL OR merchant_id = $1)
               AND ($2::text IS NULL OR category_id = $2)
               AND ($3::text IS NULL OR status = $3)
               AND ($4::text IS NULL OR title ILIKE '%' || $4 || '%'
                    OR COALESCE(subtitle, '') ILIKE '%' || $4 || '%'
                    OR COALESCE(description, '') ILIKE '%' || $4 || '%')
               AND ($5::text IS NULL OR tenant_id = $5 OR ($7::bool AND tenant_id IS NULL))
               AND ($6::bool = FALSE OR status = 'on_sale')
               AND ($6::bool = FALSE OR EXISTS (
                   SELECT 1 FROM mall_merchant m
                   WHERE m.id = merchant_id AND m.status = 'active'
               ))
             ORDER BY sort ASC, created_at_unix_ms DESC
             LIMIT $8 OFFSET $9",
        )
        .bind(&filter.merchant_id)
        .bind(&filter.category_id)
        .bind(&filter.status)
        .bind(&filter.query)
        .bind(&filter.tenant_id)
        .bind(filter.on_sale_only)
        .bind(filter.include_global)
        .bind(filter.limit.unwrap_or(i64::MAX))
        .bind(filter.offset.unwrap_or(0))
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let product = product_from(&row);
            let skus = sqlx::query(
                "SELECT * FROM mall_sku
                 WHERE product_id=$1 AND ($2::bool = FALSE OR status = 'active')
                 ORDER BY code ASC",
            )
            .bind(&product.id)
            .bind(filter.on_sale_only)
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
            out.push(ProductView {
                product,
                skus: skus.iter().map(sku_from).collect(),
            });
        }
        Ok(out)
    }

    async fn count_products(&self, filter: &ProductFilter) -> CommerceResult<u64> {
        let row = sqlx::query(
            "SELECT COUNT(*)::bigint AS total FROM mall_product
             WHERE deleted = FALSE
               AND ($1::text IS NULL OR merchant_id = $1)
               AND ($2::text IS NULL OR category_id = $2)
               AND ($3::text IS NULL OR status = $3)
               AND ($4::text IS NULL OR title ILIKE '%' || $4 || '%'
                    OR COALESCE(subtitle, '') ILIKE '%' || $4 || '%'
                    OR COALESCE(description, '') ILIKE '%' || $4 || '%')
               AND ($5::text IS NULL OR tenant_id = $5 OR ($7::bool AND tenant_id IS NULL))
               AND ($6::bool = FALSE OR status = 'on_sale')
               AND ($6::bool = FALSE OR EXISTS (
                   SELECT 1 FROM mall_merchant m
                   WHERE m.id = merchant_id AND m.status = 'active'
               ))",
        )
        .bind(&filter.merchant_id)
        .bind(&filter.category_id)
        .bind(&filter.status)
        .bind(&filter.query)
        .bind(&filter.tenant_id)
        .bind(filter.on_sale_only)
        .bind(filter.include_global)
        .fetch_one(self.pool())
        .await
        .map_err(map_err)?;
        Ok(row.get::<i64, _>("total") as u64)
    }

    async fn get_product(&self, product_id: &str) -> CommerceResult<Option<ProductView>> {
        let row = sqlx::query("SELECT * FROM mall_product WHERE id=$1 AND deleted=FALSE")
            .bind(product_id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let product = product_from(&row);
        let skus = sqlx::query("SELECT * FROM mall_sku WHERE product_id=$1 ORDER BY code ASC")
            .bind(product_id)
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        Ok(Some(ProductView {
            product,
            skus: skus.iter().map(sku_from).collect(),
        }))
    }

    async fn upsert_product(
        &self,
        mut product: Product,
        skus: Vec<Sku>,
        actor: &str,
    ) -> CommerceResult<ProductView> {
        if product.id.trim().is_empty() {
            product.id = id("prd");
        }
        if product.title.trim().is_empty() {
            return Err(CommerceError::Invalid("product title required".into()));
        }
        if !matches!(
            product.status.as_str(),
            "draft" | "on_sale" | "off_sale" | "archived"
        ) {
            return Err(CommerceError::Invalid("invalid product status".into()));
        }
        if !(0..=10_000).contains(&product.tax_bps) {
            return Err(CommerceError::Invalid("tax_bps must be 0..=10000".into()));
        }
        if skus.is_empty() {
            return Err(CommerceError::Invalid(
                "product needs at least one sku".into(),
            ));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let merchant = sqlx::query("SELECT status FROM mall_merchant WHERE id=$1")
            .bind(&product.merchant_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?;
        match merchant {
            Some(row) if row.get::<String, _>("status") == "active" => {}
            Some(_) => return Err(CommerceError::Invalid("merchant is not active".into())),
            None => return Err(CommerceError::Invalid("unknown merchant".into())),
        }
        if let Some(category) = &product.category_id {
            let exists = sqlx::query("SELECT 1 FROM mall_category WHERE id=$1")
                .bind(category)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .is_some();
            if !exists {
                return Err(CommerceError::Invalid("unknown category".into()));
            }
        }
        if let Some(brand) = &product.brand_id {
            let exists = sqlx::query("SELECT 1 FROM mall_brand WHERE id=$1")
                .bind(brand)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .is_some();
            if !exists {
                return Err(CommerceError::Invalid("unknown brand".into()));
            }
        }
        if let Some(template) = &product.freight_template_id {
            let exists = sqlx::query("SELECT 1 FROM mall_freight_template WHERE id=$1")
                .bind(template)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .is_some();
            if !exists {
                return Err(CommerceError::Invalid("unknown freight template".into()));
            }
        }
        let now = now_ms();
        let existing =
            sqlx::query("SELECT version, created_at_unix_ms, sales FROM mall_product WHERE id=$1")
                .bind(&product.id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?;
        let (version, created, sales) = existing
            .as_ref()
            .map(|r| {
                (
                    r.get::<i64, _>("version") + 1,
                    r.get::<i64, _>("created_at_unix_ms"),
                    r.get::<i64, _>("sales"),
                )
            })
            .unwrap_or((1, now, 0));
        let images = serde_json::to_value(&product.images).unwrap_or_else(|_| Value::Array(vec![]));
        sqlx::query(
            "INSERT INTO mall_product
             (id,merchant_id,category_id,brand_id,freight_template_id,title,subtitle,description,images,status,sort,sales,tax_bps,tenant_id,deleted,version,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,FALSE,$16,$17)
             ON CONFLICT (id) DO UPDATE SET
               merchant_id=EXCLUDED.merchant_id, category_id=EXCLUDED.category_id,
               brand_id=EXCLUDED.brand_id, freight_template_id=EXCLUDED.freight_template_id,
               title=EXCLUDED.title, subtitle=EXCLUDED.subtitle, description=EXCLUDED.description,
               images=EXCLUDED.images, status=EXCLUDED.status, sort=EXCLUDED.sort,
               tax_bps=EXCLUDED.tax_bps, tenant_id=EXCLUDED.tenant_id, version=EXCLUDED.version,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&product.id)
        .bind(&product.merchant_id)
        .bind(&product.category_id)
        .bind(&product.brand_id)
        .bind(&product.freight_template_id)
        .bind(product.title.trim())
        .bind(&product.subtitle)
        .bind(&product.description)
        .bind(images)
        .bind(&product.status)
        .bind(product.sort)
        .bind(sales)
        .bind(product.tax_bps)
        .bind(&product.tenant_id)
        .bind(version)
        .bind(created)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;

        let mut seen = std::collections::BTreeSet::new();
        let mut kept = Vec::with_capacity(skus.len());
        for mut sku in skus {
            if sku.code.trim().is_empty() {
                return Err(CommerceError::Invalid("sku code required".into()));
            }
            if !seen.insert(sku.code.clone()) {
                return Err(CommerceError::Conflict("duplicate sku code".into()));
            }
            if sku.price_cents < 0 || sku.stock < 0 || sku.reserved < 0 {
                return Err(CommerceError::Invalid("invalid sku price/stock".into()));
            }
            if !matches!(sku.status.as_str(), "active" | "disabled") {
                return Err(CommerceError::Invalid("invalid sku status".into()));
            }
            if sku.id.trim().is_empty() {
                sku.id = id("sku");
            }
            let existing = sqlx::query(
                "SELECT version, created_at_unix_ms, reserved, stock
                 FROM mall_sku WHERE id=$1 FOR UPDATE",
            )
            .bind(&sku.id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?;
            let (version, created, reserved, previous_stock) = existing
                .as_ref()
                .map(|r| {
                    (
                        r.get::<i64, _>("version") + 1,
                        r.get::<i64, _>("created_at_unix_ms"),
                        r.get::<i64, _>("reserved"),
                        r.get::<i64, _>("stock"),
                    )
                })
                .unwrap_or((1, now, 0, 0));
            if existing.is_some() {
                sku.stock = previous_stock;
            }
            let spec = serde_json::to_value(&sku.spec).unwrap_or(Value::Null);
            sqlx::query(
                "INSERT INTO mall_sku
                 (id,product_id,merchant_id,code,spec,price_cents,compare_at_cents,cost_cents,stock,reserved,status,version,created_at_unix_ms,updated_at_unix_ms)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
                 ON CONFLICT (id) DO UPDATE SET
                   code=EXCLUDED.code, spec=EXCLUDED.spec, price_cents=EXCLUDED.price_cents,
                   compare_at_cents=EXCLUDED.compare_at_cents, cost_cents=EXCLUDED.cost_cents,
                   stock=EXCLUDED.stock, status=EXCLUDED.status, version=EXCLUDED.version,
                   updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
            )
            .bind(&sku.id)
            .bind(&product.id)
            .bind(&product.merchant_id)
            .bind(sku.code.trim())
            .bind(spec)
            .bind(sku.price_cents)
            .bind(sku.compare_at_cents)
            .bind(sku.cost_cents)
            .bind(sku.stock)
            .bind(reserved)
            .bind(&sku.status)
            .bind(version)
            .bind(created)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(|err| match err {
                sqlx::Error::Database(db) if db.message().contains("unique") => {
                    CommerceError::Conflict("duplicate sku code".into())
                }
                other => map_err(other),
            })?;
            let delta = sku.stock - previous_stock;
            if delta != 0 {
                sqlx::query(
                    "INSERT INTO mall_inventory_ledger
                     (id,sku_id,order_id,delta_stock,delta_reserved,reason,actor,created_at_unix_ms)
                     VALUES ($1,$2,NULL,$3,0,$4,$5,$6)",
                )
                .bind(id("inv"))
                .bind(&sku.id)
                .bind(delta)
                .bind(if existing.is_some() {
                    "product_edit"
                } else {
                    "product_create"
                })
                .bind(actor)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            }
            kept.push(sku.id.clone());
        }
        let reserved = sqlx::query(
            "SELECT id FROM mall_sku
             WHERE product_id=$1 AND (reserved > 0 OR stock > 0)
               AND NOT (id = ANY($2))",
        )
        .bind(&product.id)
        .bind(&kept)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        if !reserved.is_empty() {
            return Err(CommerceError::Conflict(
                "cannot remove skus with remaining stock or reservations".into(),
            ));
        }
        sqlx::query("DELETE FROM mall_sku WHERE product_id=$1 AND NOT (id = ANY($2))")
            .bind(&product.id)
            .bind(&kept)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        self.get_product(&product.id)
            .await?
            .ok_or(CommerceError::NotFound)
    }

    async fn adjust_stock(
        &self,
        sku_id: &str,
        delta: i64,
        reason: &str,
        actor: &str,
    ) -> CommerceResult<Sku> {
        if delta == 0 {
            return Err(CommerceError::Invalid("delta must be non-zero".into()));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let res = sqlx::query(
            "UPDATE mall_sku SET stock = stock + $1, version=version+1, updated_at_unix_ms=$2
             WHERE id=$3 AND stock + $1 >= 0",
        )
        .bind(delta)
        .bind(now_ms())
        .bind(sku_id)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        if res.rows_affected() == 0 {
            return Err(CommerceError::Conflict(
                "stock would go negative or sku missing".into(),
            ));
        }
        sqlx::query(
            "INSERT INTO mall_inventory_ledger
             (id,sku_id,order_id,delta_stock,delta_reserved,reason,actor,created_at_unix_ms)
             VALUES ($1,$2,NULL,$3,0,$4,$5,$6)",
        )
        .bind(id("inv"))
        .bind(sku_id)
        .bind(delta)
        .bind(reason)
        .bind(actor)
        .bind(now_ms())
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_sku WHERE id=$1")
            .bind(sku_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        Ok(sku_from(&row))
    }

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
            let line_tax = line_total.saturating_mul(product.tax_bps as i64) / 10_000;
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
            (subtotal.saturating_mul(member_discount_bps as i64) / 10_000).clamp(0, subtotal);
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
            let last = group_totals.len().saturating_sub(1);
            let mut allocated = 0i64;
            for (index, (merchant, group_total)) in group_totals.iter().enumerate() {
                let share = if index == last {
                    discount - allocated
                } else {
                    discount.saturating_mul(*group_total) / subtotal
                };
                allocated += share;
                discounts.insert(merchant.clone(), share);
            }
        }
        let mut member_discounts: std::collections::BTreeMap<String, i64> =
            std::collections::BTreeMap::new();
        if member_discount_total > 0 {
            let last = group_totals.len().saturating_sub(1);
            let mut allocated = 0i64;
            for (index, (merchant, group_total)) in group_totals.iter().enumerate() {
                let share = if index == last {
                    member_discount_total - allocated
                } else {
                    member_discount_total.saturating_mul(*group_total) / subtotal
                };
                allocated += share;
                member_discounts.insert(merchant.clone(), share);
            }
        }
        let remaining_after = (subtotal - coupon_total - member_discount_total).max(0);
        let points_used = request
            .points_to_use
            .max(0)
            .min(points_available)
            .min(remaining_after);
        let mut points_discounts: std::collections::BTreeMap<String, i64> =
            std::collections::BTreeMap::new();
        if points_used > 0 {
            let last = group_totals.len().saturating_sub(1);
            let mut allocated = 0i64;
            for (index, (merchant, group_total)) in group_totals.iter().enumerate() {
                let share = if index == last {
                    points_used - allocated
                } else {
                    points_used.saturating_mul(*group_total) / subtotal
                };
                allocated += share;
                points_discounts.insert(merchant.clone(), share);
            }
        }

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
            if let Some(best) = reductions
                .iter()
                .filter(|row| row.threshold_cents <= *group_total)
                .max_by_key(|row| row.discount_cents)
            {
                full_discounts.insert(merchant.clone(), best.discount_cents.min(*group_total));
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
            let points_discount = raw_points.min(total);
            let member_discount = raw_member.min(total - points_discount);
            let discount = raw_discount.min(total - points_discount - member_discount);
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
            let shipping = if request
                .promotion
                .as_ref()
                .is_some_and(|promotion| promotion.free_shipping)
                || base == 0
                || (threshold > 0 && total >= threshold)
            {
                0
            } else {
                base
            };
            let payable =
                total - discount - member_discount - points_discount + tax_total + shipping;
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
        if order.status != "pending_payment" {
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
            let points = paid.amount_cents / 100;
            if points > 0 {
                sqlx::query(
                    "INSERT INTO mall_member_account (tenant_id, member_id)
                     VALUES ($1,$2) ON CONFLICT (tenant_id, member_id) DO NOTHING",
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
        let fee = paid.amount_cents.saturating_mul(bps as i64) / 10_000;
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
        if order.status != "paid" {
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
        if order.status != "shipped" {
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
        if order.status != "pending_payment" {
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
        if request.amount_cents > order.paid_cents - order.refunded_cents {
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
            let remaining_qty = item.quantity - item.refunded_quantity;
            let quantity = request.quantity.ok_or_else(|| {
                CommerceError::Invalid("refund quantity required for item refunds".into())
            })?;
            if quantity <= 0 || quantity > remaining_qty {
                return Err(CommerceError::Invalid("invalid refund quantity".into()));
            }
            let remaining_amount = item
                .total_cents
                .saturating_add(item.tax_cents)
                .saturating_mul(quantity as i64)
                / item.quantity.max(1) as i64;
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
            if refund.amount_cents > order.paid_cents - order.refunded_cents {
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
                let remaining = item.quantity - item.refunded_quantity;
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
            let commission_back = if remaining_paid > 0 {
                remaining_commission.saturating_mul(refund.amount_cents) / remaining_paid
            } else {
                0
            };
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
            let payment_status = if refunded >= order.paid_cents {
                "refunded"
            } else {
                "partially_refunded"
            };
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
            if !shipped {
                let all_refunded: bool = sqlx::query(
                    "SELECT COALESCE(bool_and(refunded_quantity >= quantity), TRUE) FROM mall_order_item WHERE order_id=$1",
                )
                .bind(&order.id)
                .fetch_one(&mut *tx)
                .await
                .map_err(map_err)?
                .get(0);
                if all_refunded {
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

    async fn list_cart(
        &self,
        tenant_id: &str,
        buyer_id: &str,
    ) -> CommerceResult<Vec<CartItemView>> {
        let rows = sqlx::query(
            "SELECT c.id, c.sku_id, c.quantity, c.selected,
                    s.product_id, s.code AS sku_code, s.spec, s.price_cents, s.stock,
                    s.status AS sku_status, p.title AS product_title, p.status AS product_status,
                    p.deleted AS product_deleted, m.status AS merchant_status
             FROM mall_cart_item c
             JOIN mall_sku s ON s.id = c.sku_id
             JOIN mall_product p ON p.id = s.product_id
             JOIN mall_merchant m ON m.id = s.merchant_id
             WHERE c.tenant_id=$1 AND c.buyer_id=$2
             ORDER BY c.updated_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(buyer_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(cart_view_from).collect())
    }

    async fn upsert_cart_item(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
        quantity: i32,
    ) -> CommerceResult<CartItemView> {
        if quantity <= 0 || quantity > 9999 {
            return Err(CommerceError::Invalid("invalid cart quantity".into()));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query(
            "SELECT s.product_id, s.code AS sku_code, s.spec, s.price_cents, s.stock,
                    s.status AS sku_status, p.title AS product_title, p.status AS product_status,
                    p.deleted AS product_deleted, p.tenant_id AS product_tenant,
                    m.status AS merchant_status
             FROM mall_sku s
             JOIN mall_product p ON p.id = s.product_id
             JOIN mall_merchant m ON m.id = s.merchant_id
             WHERE s.id=$1",
        )
        .bind(sku_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        let product_tenant: Option<String> = row.get("product_tenant");
        if product_tenant
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        let product_status: String = row.get("product_status");
        let product_deleted: bool = row.get("product_deleted");
        let sku_status: String = row.get("sku_status");
        let merchant_status: String = row.get("merchant_status");
        if product_deleted || product_status != "on_sale" || sku_status != "active" {
            return Err(CommerceError::Conflict("sku is not on sale".into()));
        }
        if merchant_status != "active" {
            return Err(CommerceError::Conflict("merchant is not active".into()));
        }
        let stock: i64 = row.get("stock");
        if stock < quantity as i64 {
            return Err(CommerceError::Conflict(format!(
                "insufficient stock for {}",
                row.get::<String, _>("sku_code")
            )));
        }
        let existing = sqlx::query(
            "SELECT 1 FROM mall_cart_item WHERE tenant_id=$1 AND buyer_id=$2 AND sku_id=$3",
        )
        .bind(tenant_id)
        .bind(buyer_id)
        .bind(sku_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .is_some();
        if !existing {
            let count: i64 = sqlx::query(
                "SELECT COUNT(*)::bigint FROM mall_cart_item WHERE tenant_id=$1 AND buyer_id=$2",
            )
            .bind(tenant_id)
            .bind(buyer_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_err)?
            .get(0);
            if count >= 100 {
                return Err(CommerceError::Conflict("cart is full".into()));
            }
        }
        let now = now_ms();
        let cart_id: String = sqlx::query(
            "INSERT INTO mall_cart_item
             (id, tenant_id, buyer_id, sku_id, quantity, selected, created_at_unix_ms, updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,TRUE,$6,$6)
             ON CONFLICT (tenant_id, buyer_id, sku_id) DO UPDATE SET
               quantity = EXCLUDED.quantity,
               updated_at_unix_ms = EXCLUDED.updated_at_unix_ms
             RETURNING id",
        )
        .bind(id("cart"))
        .bind(tenant_id)
        .bind(buyer_id)
        .bind(sku_id)
        .bind(quantity)
        .bind(now)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_err)?
        .get(0);
        tx.commit().await.map_err(map_err)?;
        Ok(CartItemView {
            id: cart_id,
            sku_id: sku_id.to_string(),
            product_id: row.get("product_id"),
            product_title: row.get("product_title"),
            sku_code: row.get("sku_code"),
            spec: row.get("spec"),
            price_cents: row.get("price_cents"),
            stock,
            quantity,
            selected: true,
            available: true,
        })
    }

    async fn set_cart_selected(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
        selected: bool,
    ) -> CommerceResult<()> {
        let result = sqlx::query(
            "UPDATE mall_cart_item SET selected=$4, updated_at_unix_ms=$5
             WHERE tenant_id=$1 AND buyer_id=$2 AND sku_id=$3",
        )
        .bind(tenant_id)
        .bind(buyer_id)
        .bind(sku_id)
        .bind(selected)
        .bind(now_ms())
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        if result.rows_affected() == 0 {
            return Err(CommerceError::NotFound);
        }
        Ok(())
    }

    async fn remove_cart_item(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
    ) -> CommerceResult<()> {
        sqlx::query("DELETE FROM mall_cart_item WHERE tenant_id=$1 AND buyer_id=$2 AND sku_id=$3")
            .bind(tenant_id)
            .bind(buyer_id)
            .bind(sku_id)
            .execute(self.pool())
            .await
            .map_err(map_err)?;
        Ok(())
    }

    async fn clear_selected_cart(&self, tenant_id: &str, buyer_id: &str) -> CommerceResult<()> {
        sqlx::query(
            "DELETE FROM mall_cart_item WHERE tenant_id=$1 AND buyer_id=$2 AND selected=TRUE",
        )
        .bind(tenant_id)
        .bind(buyer_id)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        Ok(())
    }

    async fn list_coupons(
        &self,
        tenant_id: Option<&str>,
        include_global: bool,
    ) -> CommerceResult<Vec<Coupon>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_coupon
             WHERE ($1::text IS NULL OR tenant_id=$1 OR ($2::bool AND tenant_id IS NULL))
             ORDER BY created_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(include_global)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(coupon_from).collect())
    }

    async fn upsert_coupon(&self, mut coupon: Coupon) -> CommerceResult<Coupon> {
        coupon.code = coupon.code.trim().to_ascii_uppercase();
        coupon.name = coupon.name.trim().to_string();
        if coupon.code.is_empty() || coupon.name.is_empty() {
            return Err(CommerceError::Invalid(
                "coupon code and name required".into(),
            ));
        }
        if !matches!(coupon.kind.as_str(), "fixed" | "percent") || coupon.value <= 0 {
            return Err(CommerceError::Invalid(
                "invalid coupon kind or value".into(),
            ));
        }
        if coupon.kind == "percent" && coupon.value > 10_000 {
            return Err(CommerceError::Invalid(
                "percent coupon cannot exceed 100%".into(),
            ));
        }
        if !matches!(coupon.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid coupon status".into()));
        }
        coupon.currency = validate_currency(&coupon.currency)?;
        if coupon.ends_at_unix_ms <= coupon.starts_at_unix_ms {
            return Err(CommerceError::Invalid("coupon window is invalid".into()));
        }
        if coupon.total_quota < 0 || coupon.per_member_limit <= 0 {
            return Err(CommerceError::Invalid("coupon quota is invalid".into()));
        }
        let now = now_ms();
        if coupon.id.is_empty() {
            coupon.id = id("cpn");
        }
        let existing =
            sqlx::query("SELECT created_at_unix_ms, used_count FROM mall_coupon WHERE id=$1")
                .bind(&coupon.id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_err)?;
        let (created, used_count) = existing
            .as_ref()
            .map(|row| {
                (
                    row.get::<i64, _>("created_at_unix_ms"),
                    row.get::<i32, _>("used_count"),
                )
            })
            .unwrap_or((now, 0));
        sqlx::query(
            "INSERT INTO mall_coupon
             (id,code,name,kind,value,min_spend_cents,max_discount_cents,
              starts_at_unix_ms,ends_at_unix_ms,total_quota,per_member_limit,used_count,
              status,currency,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)
             ON CONFLICT (id) DO UPDATE SET
               code=EXCLUDED.code, name=EXCLUDED.name, kind=EXCLUDED.kind,
               value=EXCLUDED.value, min_spend_cents=EXCLUDED.min_spend_cents,
               max_discount_cents=EXCLUDED.max_discount_cents,
               starts_at_unix_ms=EXCLUDED.starts_at_unix_ms,
               ends_at_unix_ms=EXCLUDED.ends_at_unix_ms,
               total_quota=EXCLUDED.total_quota,
               per_member_limit=EXCLUDED.per_member_limit,
               status=EXCLUDED.status, currency=EXCLUDED.currency,
               tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&coupon.id)
        .bind(&coupon.code)
        .bind(&coupon.name)
        .bind(&coupon.kind)
        .bind(coupon.value)
        .bind(coupon.min_spend_cents)
        .bind(coupon.max_discount_cents)
        .bind(coupon.starts_at_unix_ms as i64)
        .bind(coupon.ends_at_unix_ms as i64)
        .bind(coupon.total_quota)
        .bind(coupon.per_member_limit)
        .bind(used_count)
        .bind(&coupon.status)
        .bind(&coupon.currency)
        .bind(&coupon.tenant_id)
        .bind(created)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(|err| match err {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("coupon code already exists".into())
            }
            other => map_err(other),
        })?;
        let row = sqlx::query("SELECT * FROM mall_coupon WHERE id=$1")
            .bind(&coupon.id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(coupon_from(&row))
    }

    async fn claim_coupon(
        &self,
        tenant_id: &str,
        member_id: &str,
        code: &str,
    ) -> CommerceResult<CouponClaimView> {
        let code = code.trim().to_ascii_uppercase();
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let coupon_row = sqlx::query(
            "SELECT * FROM mall_coupon
             WHERE code=$1 AND (tenant_id=$2 OR tenant_id IS NULL)
               AND status='active'
             FOR UPDATE",
        )
        .bind(&code)
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        let coupon = coupon_from(&coupon_row);
        let now = now_ms() as u64;
        coupon.discount(coupon.min_spend_cents, now)?;
        if coupon.total_quota > 0 && coupon.used_count >= coupon.total_quota {
            return Err(CommerceError::Conflict("coupon quota exhausted".into()));
        }
        let claimed: i64 = sqlx::query(
            "SELECT COUNT(*)::bigint FROM mall_coupon_claim
             WHERE coupon_id=$1 AND tenant_id=$2 AND member_id=$3",
        )
        .bind(&coupon.id)
        .bind(tenant_id)
        .bind(member_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_err)?
        .get(0);
        if claimed >= coupon.per_member_limit as i64 {
            return Err(CommerceError::Conflict("coupon claim limit reached".into()));
        }
        sqlx::query("UPDATE mall_coupon SET used_count = used_count + 1 WHERE id=$1")
            .bind(&coupon.id)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        let claim = CouponClaim {
            id: id("cc"),
            coupon_id: coupon.id.clone(),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            status: "unused".into(),
            order_id: None,
            claimed_at_unix_ms: now,
            used_at_unix_ms: None,
        };
        sqlx::query(
            "INSERT INTO mall_coupon_claim
             (id,coupon_id,tenant_id,member_id,status,order_id,claimed_at_unix_ms,used_at_unix_ms)
             VALUES ($1,$2,$3,$4,'unused',NULL,$5,NULL)",
        )
        .bind(&claim.id)
        .bind(&claim.coupon_id)
        .bind(&claim.tenant_id)
        .bind(&claim.member_id)
        .bind(claim.claimed_at_unix_ms as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        Ok(CouponClaimView { claim, coupon })
    }

    async fn list_member_coupons(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<Vec<CouponClaimView>> {
        let rows = sqlx::query(
            "SELECT cc.id AS claim_id, cc.coupon_id, cc.tenant_id AS claim_tenant_id,
                    cc.member_id, cc.status AS claim_status, cc.order_id,
                    cc.claimed_at_unix_ms, cc.used_at_unix_ms,
                    c.*
             FROM mall_coupon_claim cc
             JOIN mall_coupon c ON c.id = cc.coupon_id
             WHERE cc.tenant_id=$1 AND cc.member_id=$2
             ORDER BY cc.claimed_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows
            .iter()
            .map(|row| {
                let claim = CouponClaim {
                    id: row.get("claim_id"),
                    coupon_id: row.get("coupon_id"),
                    tenant_id: row.get("claim_tenant_id"),
                    member_id: row.get("member_id"),
                    status: row.get("claim_status"),
                    order_id: row.get("order_id"),
                    claimed_at_unix_ms: row.get::<i64, _>("claimed_at_unix_ms") as u64,
                    used_at_unix_ms: row
                        .get::<Option<i64>, _>("used_at_unix_ms")
                        .map(|value| value as u64),
                };
                CouponClaimView {
                    claim,
                    coupon: coupon_from(row),
                }
            })
            .collect())
    }

    async fn sales_report(
        &self,
        tenant_id: Option<&str>,
        from_unix_ms: u64,
        to_unix_ms: u64,
    ) -> CommerceResult<Vec<SalesReportRow>> {
        let rows = sqlx::query(
            "SELECT to_char(to_timestamp(created_at_unix_ms / 1000.0), 'YYYY-MM-DD') AS period,
                    merchant_id, currency,
                    COUNT(*)::bigint AS orders,
                    COALESCE(SUM(payable_cents),0)::bigint AS gross_cents,
                    COALESCE(SUM(paid_cents),0)::bigint AS paid_cents,
                    COALESCE(SUM(refunded_cents),0)::bigint AS refunded_cents
             FROM mall_order
             WHERE created_at_unix_ms >= $1 AND created_at_unix_ms <= $2
               AND status IN ('paid','shipped','completed')
               AND ($3::text IS NULL OR tenant_id=$3)
             GROUP BY 1, 2, 3
             ORDER BY 1 DESC, 2 ASC",
        )
        .bind(from_unix_ms as i64)
        .bind(to_unix_ms as i64)
        .bind(tenant_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows
            .iter()
            .map(|row| SalesReportRow {
                period: row.get("period"),
                merchant_id: row.get("merchant_id"),
                currency: row.get("currency"),
                orders: row.get("orders"),
                gross_cents: row.get("gross_cents"),
                paid_cents: row.get("paid_cents"),
                refunded_cents: row.get("refunded_cents"),
            })
            .collect())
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
        if !matches!(status.as_str(), "paid" | "shipped" | "completed") {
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
        if quantity as i64 > ordered as i64 - reserved {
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
        let allowed = matches!(
            (current.as_str(), status),
            ("requested", "approved")
                | ("requested", "rejected")
                | ("approved", "received")
                | ("received", "inspected")
        );
        if !allowed {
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

    async fn create_review(
        &self,
        tenant_id: &str,
        member_id: &str,
        order_item_id: &str,
        rating: i32,
        content: &str,
        images: Vec<String>,
    ) -> CommerceResult<Review> {
        if !(1..=5).contains(&rating) || content.trim().is_empty() {
            return Err(CommerceError::Invalid("invalid review".into()));
        }
        if images.len() > 9 {
            return Err(CommerceError::Invalid("too many review images".into()));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query(
            "SELECT oi.product_id, o.status, o.buyer_id, o.tenant_id
             FROM mall_order_item oi JOIN mall_order o ON o.id = oi.order_id
             WHERE oi.id=$1",
        )
        .bind(order_item_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        let order_tenant: Option<String> = row.get("tenant_id");
        let buyer_id: String = row.get("buyer_id");
        let status: String = row.get("status");
        let product_id: String = row.get("product_id");
        if order_tenant.as_deref() != Some(tenant_id) || buyer_id != member_id {
            return Err(CommerceError::NotFound);
        }
        if status != "completed" {
            return Err(CommerceError::Conflict(
                "reviews require a completed order".into(),
            ));
        }
        let exists = sqlx::query("SELECT 1 FROM mall_review WHERE order_item_id=$1")
            .bind(order_item_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .is_some();
        if exists {
            return Err(CommerceError::Conflict("item already reviewed".into()));
        }
        let now = now_ms();
        let review = Review {
            id: id("rev"),
            product_id,
            order_item_id: order_item_id.to_string(),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            rating,
            content: content.trim().to_string(),
            images,
            status: "pending".into(),
            reply: None,
            created_at_unix_ms: now as u64,
            updated_at_unix_ms: now as u64,
        };
        sqlx::query(
            "INSERT INTO mall_review
             (id,product_id,order_item_id,tenant_id,member_id,rating,content,images,status,reply,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'pending',NULL,$9,$9)",
        )
        .bind(&review.id)
        .bind(&review.product_id)
        .bind(&review.order_item_id)
        .bind(&review.tenant_id)
        .bind(&review.member_id)
        .bind(review.rating)
        .bind(&review.content)
        .bind(serde_json::to_value(&review.images).unwrap_or_else(|_| Value::Array(vec![])))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|err| match err {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("item already reviewed".into())
            }
            other => map_err(other),
        })?;
        tx.commit().await.map_err(map_err)?;
        Ok(review)
    }

    async fn list_reviews(
        &self,
        tenant_id: Option<&str>,
        product_id: Option<&str>,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> CommerceResult<Vec<Review>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_review
             WHERE ($1::text IS NULL OR tenant_id=$1)
               AND ($2::text IS NULL OR product_id=$2)
               AND ($3::text IS NULL OR status=$3)
             ORDER BY created_at_unix_ms DESC
             LIMIT $4 OFFSET $5",
        )
        .bind(tenant_id)
        .bind(product_id)
        .bind(status)
        .bind(if limit <= 0 { i64::MAX } else { limit })
        .bind(offset.max(0))
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(review_from).collect())
    }

    async fn moderate_review(
        &self,
        review_id: &str,
        status: &str,
        reply: Option<&str>,
    ) -> CommerceResult<Review> {
        if !matches!(status, "approved" | "rejected") {
            return Err(CommerceError::Invalid("invalid review status".into()));
        }
        let row = sqlx::query(
            "UPDATE mall_review SET status=$2, reply=COALESCE($3, reply),
                updated_at_unix_ms=$4
             WHERE id=$1
             RETURNING *",
        )
        .bind(review_id)
        .bind(status)
        .bind(reply)
        .bind(now_ms())
        .fetch_optional(self.pool())
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        Ok(review_from(&row))
    }

    async fn request_invoice(
        &self,
        tenant_id: &str,
        member_id: &str,
        order_id: &str,
        kind: &str,
        title: &str,
        tax_no: Option<&str>,
        email: Option<&str>,
    ) -> CommerceResult<InvoiceRequest> {
        if !matches!(kind, "personal" | "company") || title.trim().is_empty() {
            return Err(CommerceError::Invalid("invalid invoice request".into()));
        }
        if kind == "company" && tax_no.map(str::trim).unwrap_or("").is_empty() {
            return Err(CommerceError::Invalid(
                "company invoices need a tax number".into(),
            ));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let order = sqlx::query("SELECT buyer_id, tenant_id, status FROM mall_order WHERE id=$1")
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let order_tenant: Option<String> = order.get("tenant_id");
        let buyer_id: String = order.get("buyer_id");
        let status: String = order.get("status");
        if order_tenant.as_deref() != Some(tenant_id) || buyer_id != member_id {
            return Err(CommerceError::NotFound);
        }
        if !matches!(status.as_str(), "paid" | "shipped" | "completed") {
            return Err(CommerceError::Conflict(
                "invoice requires a paid order".into(),
            ));
        }
        let exists = sqlx::query("SELECT 1 FROM mall_invoice_request WHERE order_id=$1")
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .is_some();
        if exists {
            return Err(CommerceError::Conflict("invoice already requested".into()));
        }
        let now = now_ms();
        let invoice = InvoiceRequest {
            id: id("invr"),
            order_id: order_id.to_string(),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            kind: kind.to_string(),
            title: title.trim().to_string(),
            tax_no: tax_no
                .map(|value| value.trim().to_string())
                .filter(|v| !v.is_empty()),
            email: email
                .map(|value| value.trim().to_string())
                .filter(|v| !v.is_empty()),
            status: "requested".into(),
            invoice_url: None,
            note: None,
            created_at_unix_ms: now as u64,
            updated_at_unix_ms: now as u64,
        };
        sqlx::query(
            "INSERT INTO mall_invoice_request
             (id,order_id,tenant_id,member_id,kind,title,tax_no,email,status,invoice_url,note,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'requested',NULL,NULL,$9,$9)",
        )
        .bind(&invoice.id)
        .bind(&invoice.order_id)
        .bind(&invoice.tenant_id)
        .bind(&invoice.member_id)
        .bind(&invoice.kind)
        .bind(&invoice.title)
        .bind(&invoice.tax_no)
        .bind(&invoice.email)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|err| match err {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("invoice already requested".into())
            }
            other => map_err(other),
        })?;
        tx.commit().await.map_err(map_err)?;
        Ok(invoice)
    }

    async fn list_invoices(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
        status: Option<&str>,
    ) -> CommerceResult<Vec<InvoiceRequest>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_invoice_request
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
        Ok(rows.iter().map(invoice_from).collect())
    }

    async fn decide_invoice(
        &self,
        invoice_id: &str,
        status: &str,
        invoice_url: Option<&str>,
        note: Option<&str>,
    ) -> CommerceResult<InvoiceRequest> {
        if !matches!(status, "issued" | "rejected") {
            return Err(CommerceError::Invalid("invalid invoice status".into()));
        }
        let row = sqlx::query(
            "UPDATE mall_invoice_request
             SET status=$2, invoice_url=$3, note=$4, updated_at_unix_ms=$5
             WHERE id=$1
             RETURNING *",
        )
        .bind(invoice_id)
        .bind(status)
        .bind(invoice_url)
        .bind(note)
        .bind(now_ms())
        .fetch_optional(self.pool())
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        Ok(invoice_from(&row))
    }

    async fn merchant_ledger(
        &self,
        merchant_id: &str,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Vec<MerchantLedgerEntry>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_merchant_ledger
             WHERE merchant_id=$1 AND ($2::text IS NULL OR tenant_id=$2)
             ORDER BY created_at_unix_ms DESC",
        )
        .bind(merchant_id)
        .bind(tenant_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(ledger_from).collect())
    }

    async fn merchant_balance(
        &self,
        merchant_id: &str,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Money> {
        let row = sqlx::query(
            "SELECT COALESCE(SUM(amount_cents),0) AS balance
             FROM mall_merchant_ledger
             WHERE merchant_id=$1 AND settled=FALSE
               AND ($2::text IS NULL OR tenant_id=$2)",
        )
        .bind(merchant_id)
        .bind(tenant_id)
        .fetch_one(self.pool())
        .await
        .map_err(map_err)?;
        Ok(row.get::<i64, _>("balance"))
    }

    async fn settle_merchant(
        &self,
        merchant_id: &str,
        period_start: &str,
        period_end: &str,
        _actor: &str,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Settlement> {
        if period_start.trim().is_empty()
            || period_end.trim().is_empty()
            || period_end < period_start
        {
            return Err(CommerceError::Invalid("invalid settlement period".into()));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let rows = sqlx::query(
            "SELECT * FROM mall_merchant_ledger
             WHERE merchant_id=$1 AND settled=FALSE
               AND ($2::text IS NULL OR tenant_id=$2)
             ORDER BY created_at_unix_ms
             FOR UPDATE",
        )
        .bind(merchant_id)
        .bind(tenant_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        if rows.is_empty() {
            return Err(CommerceError::Conflict("no unsettled balance".into()));
        }
        let selected: Vec<&sqlx::postgres::PgRow> = rows
            .iter()
            .filter(|row| {
                let day = day_key(row.get::<i64, _>("created_at_unix_ms"));
                day.as_str() >= period_start && day.as_str() <= period_end
            })
            .collect();
        if selected.is_empty() {
            return Err(CommerceError::Conflict(
                "no unsettled balance in period".into(),
            ));
        }
        let mut gross = 0i64;
        let mut commission = 0i64;
        let mut refunds = 0i64;
        let mut net = 0i64;
        for row in &selected {
            let entry = ledger_from(row);
            net += entry.amount_cents;
            match entry.kind.as_str() {
                "order_paid" => gross += entry.amount_cents,
                "commission" => commission += -entry.amount_cents,
                "refund" => refunds += -entry.amount_cents,
                "commission_refund" => commission -= entry.amount_cents,
                _ => {}
            }
        }
        let settlement = Settlement {
            id: id("stl"),
            merchant_id: merchant_id.into(),
            tenant_id: tenant_id.map(str::to_string),
            period_start: period_start.into(),
            period_end: period_end.into(),
            gross_cents: gross,
            commission_cents: commission,
            refund_cents: refunds,
            net_cents: net,
            status: "pending".into(),
            created_at_unix_ms: now_ms() as u64,
            paid_at_unix_ms: None,
        };
        sqlx::query(
            "INSERT INTO mall_settlement
             (id,merchant_id,tenant_id,period_start,period_end,gross_cents,commission_cents,refund_cents,net_cents,status,created_at_unix_ms,paid_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,'pending',$10,NULL)",
        )
        .bind(&settlement.id)
        .bind(&settlement.merchant_id)
        .bind(&settlement.tenant_id)
        .bind(&settlement.period_start)
        .bind(&settlement.period_end)
        .bind(settlement.gross_cents)
        .bind(settlement.commission_cents)
        .bind(settlement.refund_cents)
        .bind(settlement.net_cents)
        .bind(settlement.created_at_unix_ms as i64)
        .execute(&mut *tx)
        .await
        .map_err(|err| match err {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("settlement window already exists".into())
            }
            other => map_err(other),
        })?;
        for row in &selected {
            sqlx::query(
                "UPDATE mall_merchant_ledger SET settled=TRUE, settlement_id=$2 WHERE id=$1",
            )
            .bind(row.get::<String, _>("id"))
            .bind(&settlement.id)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        }
        tx.commit().await.map_err(map_err)?;
        Ok(settlement)
    }

    async fn list_settlements(
        &self,
        merchant_id: Option<&str>,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Vec<Settlement>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_settlement
             WHERE ($1::text IS NULL OR merchant_id=$1)
               AND ($2::text IS NULL OR tenant_id=$2)
             ORDER BY created_at_unix_ms DESC",
        )
        .bind(merchant_id)
        .bind(tenant_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(settlement_from).collect())
    }

    async fn list_group_activities(&self) -> CommerceResult<Vec<GroupActivity>> {
        let rows =
            sqlx::query("SELECT * FROM mall_group_activity ORDER BY created_at_unix_ms DESC")
                .fetch_all(self.pool())
                .await
                .map_err(map_err)?;
        Ok(rows.iter().map(group_activity_from).collect())
    }

    async fn upsert_group_activity(
        &self,
        mut activity: GroupActivity,
    ) -> CommerceResult<GroupActivity> {
        activity.name = activity.name.trim().to_string();
        if activity.name.is_empty() || activity.sku_id.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "group activity needs name and sku".into(),
            ));
        }
        if activity.group_price_cents <= 0
            || activity.required_members < 2
            || activity.limit_per_member <= 0
            || activity.duration_hours <= 0
        {
            return Err(CommerceError::Invalid("invalid group activity".into()));
        }
        if activity.ends_at_unix_ms != 0 && activity.ends_at_unix_ms <= activity.starts_at_unix_ms {
            return Err(CommerceError::Invalid(
                "invalid group activity window".into(),
            ));
        }
        if !matches!(activity.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid(
                "invalid group activity status".into(),
            ));
        }
        let now = now_ms();
        if activity.id.is_empty() {
            activity.id = id("grp");
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let sku_exists = sqlx::query("SELECT 1 FROM mall_sku WHERE id=$1")
            .bind(&activity.sku_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .is_some();
        if !sku_exists {
            return Err(CommerceError::Invalid("unknown sku".into()));
        }
        let created = sqlx::query("SELECT created_at_unix_ms FROM mall_group_activity WHERE id=$1")
            .bind(&activity.id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .map(|row| row.get::<i64, _>("created_at_unix_ms"))
            .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_group_activity
             (id,name,sku_id,group_price_cents,required_members,limit_per_member,duration_hours,
              starts_at_unix_ms,ends_at_unix_ms,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, sku_id=EXCLUDED.sku_id,
               group_price_cents=EXCLUDED.group_price_cents,
               required_members=EXCLUDED.required_members,
               limit_per_member=EXCLUDED.limit_per_member,
               duration_hours=EXCLUDED.duration_hours,
               starts_at_unix_ms=EXCLUDED.starts_at_unix_ms,
               ends_at_unix_ms=EXCLUDED.ends_at_unix_ms,
               status=EXCLUDED.status, tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&activity.id)
        .bind(&activity.name)
        .bind(&activity.sku_id)
        .bind(activity.group_price_cents)
        .bind(activity.required_members)
        .bind(activity.limit_per_member)
        .bind(activity.duration_hours)
        .bind(activity.starts_at_unix_ms as i64)
        .bind(activity.ends_at_unix_ms as i64)
        .bind(&activity.status)
        .bind(&activity.tenant_id)
        .bind(created)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        activity.created_at_unix_ms = created as u64;
        activity.updated_at_unix_ms = now as u64;
        Ok(activity)
    }

    async fn start_group(
        &self,
        tenant_id: &str,
        member_id: &str,
        activity_id: &str,
    ) -> CommerceResult<GroupRecordView> {
        let now = now_ms();
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let activity_row = sqlx::query("SELECT * FROM mall_group_activity WHERE id=$1 FOR UPDATE")
            .bind(activity_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let activity = group_activity_from(&activity_row);
        if activity.status != "active"
            || (activity.starts_at_unix_ms > 0 && now < activity.starts_at_unix_ms as i64)
            || (activity.ends_at_unix_ms > 0 && now > activity.ends_at_unix_ms as i64)
        {
            return Err(CommerceError::Conflict(
                "group activity is not active".into(),
            ));
        }
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        let joined = sqlx::query(
            "SELECT COUNT(*) AS count FROM mall_group_member m
             JOIN mall_group_record r ON r.id = m.record_id
             WHERE m.member_id=$1 AND r.activity_id=$2",
        )
        .bind(member_id)
        .bind(activity_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_err)?
        .get::<i64, _>("count");
        if joined >= activity.limit_per_member as i64 {
            return Err(CommerceError::Conflict("group member limit reached".into()));
        }
        let record_id = id("grec");
        sqlx::query(
            "INSERT INTO mall_group_record
             (id,activity_id,leader_member_id,user_count,required_members,status,
              expire_at_unix_ms,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,1,$4,'in_progress',$5,$6,$6)",
        )
        .bind(&record_id)
        .bind(activity_id)
        .bind(member_id)
        .bind(activity.required_members)
        .bind(now + activity.duration_hours * 3_600_000)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query(
            "INSERT INTO mall_group_member (record_id,member_id,order_id,joined_at_unix_ms)
             VALUES ($1,$2,NULL,$3)",
        )
        .bind(&record_id)
        .bind(member_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        self.group_record(&record_id).await
    }

    async fn join_group(
        &self,
        tenant_id: &str,
        member_id: &str,
        record_id: &str,
    ) -> CommerceResult<GroupRecordView> {
        let now = now_ms();
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let record_row = sqlx::query("SELECT * FROM mall_group_record WHERE id=$1 FOR UPDATE")
            .bind(record_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let mut record = group_record_from(&record_row);
        if record.status == "in_progress" && now > record.expire_at_unix_ms as i64 {
            sqlx::query(
                "UPDATE mall_group_record SET status='failed', updated_at_unix_ms=$2 WHERE id=$1",
            )
            .bind(record_id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            record.status = "failed".into();
        }
        if record.status != "in_progress" {
            return Err(CommerceError::Conflict("group is not joinable".into()));
        }
        let activity_row = sqlx::query("SELECT * FROM mall_group_activity WHERE id=$1")
            .bind(&record.activity_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let activity = group_activity_from(&activity_row);
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        let already =
            sqlx::query("SELECT 1 FROM mall_group_member WHERE record_id=$1 AND member_id=$2")
                .bind(record_id)
                .bind(member_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .is_some();
        if already {
            return Err(CommerceError::Conflict("already joined this group".into()));
        }
        let joined = sqlx::query(
            "SELECT COUNT(*) AS count FROM mall_group_member m
             JOIN mall_group_record r ON r.id = m.record_id
             WHERE m.member_id=$1 AND r.activity_id=$2",
        )
        .bind(member_id)
        .bind(&record.activity_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_err)?
        .get::<i64, _>("count");
        if joined >= activity.limit_per_member as i64 {
            return Err(CommerceError::Conflict("group member limit reached".into()));
        }
        sqlx::query(
            "INSERT INTO mall_group_member (record_id,member_id,order_id,joined_at_unix_ms)
             VALUES ($1,$2,NULL,$3)",
        )
        .bind(record_id)
        .bind(member_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("duplicate") => {
                CommerceError::Conflict("already joined this group".into())
            }
            other => map_err(other),
        })?;
        record.user_count += 1;
        if record.user_count >= record.required_members {
            record.status = "success".into();
        }
        sqlx::query(
            "UPDATE mall_group_record
             SET user_count=$2, status=$3, updated_at_unix_ms=$4 WHERE id=$1",
        )
        .bind(record_id)
        .bind(record.user_count)
        .bind(&record.status)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        self.group_record(record_id).await
    }

    async fn group_record(&self, record_id: &str) -> CommerceResult<GroupRecordView> {
        let now = now_ms();
        sqlx::query(
            "UPDATE mall_group_record SET status='failed', updated_at_unix_ms=$2
             WHERE id=$1 AND status='in_progress' AND expire_at_unix_ms < $2",
        )
        .bind(record_id)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_group_record WHERE id=$1")
            .bind(record_id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        load_group_view(self.pool(), group_record_from(&row)).await
    }

    async fn list_group_records(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
    ) -> CommerceResult<Vec<GroupRecordView>> {
        let now = now_ms();
        sqlx::query(
            "UPDATE mall_group_record SET status='failed', updated_at_unix_ms=$1
             WHERE status='in_progress' AND expire_at_unix_ms < $1",
        )
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        let rows = sqlx::query(
            "SELECT r.* FROM mall_group_record r
             JOIN mall_group_activity a ON a.id = r.activity_id
             WHERE ($1::text IS NULL OR a.tenant_id IS NULL OR a.tenant_id=$1)
               AND ($2::text IS NULL OR EXISTS (
                 SELECT 1 FROM mall_group_member m
                 WHERE m.record_id = r.id AND m.member_id=$2
               ))
             ORDER BY r.created_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(load_group_view(self.pool(), group_record_from(&row)).await?);
        }
        Ok(out)
    }

    async fn claim_group_order(
        &self,
        record_id: &str,
        member_id: &str,
        order_id: &str,
    ) -> CommerceResult<GroupRecordView> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let record_row = sqlx::query("SELECT * FROM mall_group_record WHERE id=$1 FOR UPDATE")
            .bind(record_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let record = group_record_from(&record_row);
        if record.status != "success" {
            return Err(CommerceError::Conflict("group is not successful".into()));
        }
        let member = sqlx::query(
            "SELECT order_id FROM mall_group_member
             WHERE record_id=$1 AND member_id=$2 FOR UPDATE",
        )
        .bind(record_id)
        .bind(member_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        if let Some(existing) = member.get::<Option<String>, _>("order_id") {
            if existing == order_id {
                drop(tx);
                return self.group_record(record_id).await;
            }
            return Err(CommerceError::Conflict(
                "group member already ordered".into(),
            ));
        }
        sqlx::query("UPDATE mall_group_member SET order_id=$3 WHERE record_id=$1 AND member_id=$2")
            .bind(record_id)
            .bind(member_id)
            .bind(order_id)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        self.group_record(record_id).await
    }

    async fn list_bargain_activities(&self) -> CommerceResult<Vec<BargainActivity>> {
        let rows =
            sqlx::query("SELECT * FROM mall_bargain_activity ORDER BY created_at_unix_ms DESC")
                .fetch_all(self.pool())
                .await
                .map_err(map_err)?;
        Ok(rows.iter().map(bargain_activity_from).collect())
    }

    async fn upsert_bargain_activity(
        &self,
        mut activity: BargainActivity,
    ) -> CommerceResult<BargainActivity> {
        activity.name = activity.name.trim().to_string();
        if activity.name.is_empty() || activity.sku_id.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "bargain activity needs name and sku".into(),
            ));
        }
        if activity.first_price_cents < activity.floor_price_cents
            || activity.floor_price_cents < 0
            || activity.min_reduce_cents <= 0
            || activity.max_reduce_cents < activity.min_reduce_cents
            || activity.help_max_count <= 0
            || activity.duration_hours <= 0
        {
            return Err(CommerceError::Invalid("invalid bargain activity".into()));
        }
        if !matches!(activity.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid(
                "invalid bargain activity status".into(),
            ));
        }
        if activity.ends_at_unix_ms != 0 && activity.ends_at_unix_ms <= activity.starts_at_unix_ms {
            return Err(CommerceError::Invalid(
                "invalid bargain activity window".into(),
            ));
        }
        let now = now_ms();
        if activity.id.is_empty() {
            activity.id = id("bgn");
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let sku_exists = sqlx::query("SELECT 1 FROM mall_sku WHERE id=$1")
            .bind(&activity.sku_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .is_some();
        if !sku_exists {
            return Err(CommerceError::Invalid("unknown sku".into()));
        }
        let created =
            sqlx::query("SELECT created_at_unix_ms FROM mall_bargain_activity WHERE id=$1")
                .bind(&activity.id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .map(|row| row.get::<i64, _>("created_at_unix_ms"))
                .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_bargain_activity
             (id,name,sku_id,first_price_cents,floor_price_cents,min_reduce_cents,
              max_reduce_cents,help_max_count,duration_hours,starts_at_unix_ms,ends_at_unix_ms,
              status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, sku_id=EXCLUDED.sku_id,
               first_price_cents=EXCLUDED.first_price_cents,
               floor_price_cents=EXCLUDED.floor_price_cents,
               min_reduce_cents=EXCLUDED.min_reduce_cents,
               max_reduce_cents=EXCLUDED.max_reduce_cents,
               help_max_count=EXCLUDED.help_max_count,
               duration_hours=EXCLUDED.duration_hours,
               starts_at_unix_ms=EXCLUDED.starts_at_unix_ms,
               ends_at_unix_ms=EXCLUDED.ends_at_unix_ms,
               status=EXCLUDED.status, tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&activity.id)
        .bind(&activity.name)
        .bind(&activity.sku_id)
        .bind(activity.first_price_cents)
        .bind(activity.floor_price_cents)
        .bind(activity.min_reduce_cents)
        .bind(activity.max_reduce_cents)
        .bind(activity.help_max_count)
        .bind(activity.duration_hours)
        .bind(activity.starts_at_unix_ms as i64)
        .bind(activity.ends_at_unix_ms as i64)
        .bind(&activity.status)
        .bind(&activity.tenant_id)
        .bind(created)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        activity.created_at_unix_ms = created as u64;
        activity.updated_at_unix_ms = now as u64;
        Ok(activity)
    }

    async fn start_bargain(
        &self,
        tenant_id: &str,
        member_id: &str,
        activity_id: &str,
    ) -> CommerceResult<BargainRecordView> {
        let now = now_ms();
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let activity_row =
            sqlx::query("SELECT * FROM mall_bargain_activity WHERE id=$1 FOR UPDATE")
                .bind(activity_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .ok_or(CommerceError::NotFound)?;
        let activity = bargain_activity_from(&activity_row);
        if activity.status != "active"
            || (activity.starts_at_unix_ms > 0 && now < activity.starts_at_unix_ms as i64)
            || (activity.ends_at_unix_ms > 0 && now > activity.ends_at_unix_ms as i64)
        {
            return Err(CommerceError::Conflict(
                "bargain activity is not active".into(),
            ));
        }
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        let active = sqlx::query(
            "SELECT 1 FROM mall_bargain_record
             WHERE activity_id=$1 AND member_id=$2 AND status IN ('in_progress','success')",
        )
        .bind(activity_id)
        .bind(member_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .is_some();
        if active {
            return Err(CommerceError::Conflict(
                "member already has an active bargain".into(),
            ));
        }
        let record = BargainRecord {
            id: id("brec"),
            activity_id: activity_id.to_string(),
            member_id: member_id.to_string(),
            current_price_cents: activity.first_price_cents,
            help_count: 0,
            status: "in_progress".into(),
            expire_at_unix_ms: (now + activity.duration_hours * 3_600_000) as u64,
            order_id: None,
            created_at_unix_ms: now as u64,
            updated_at_unix_ms: now as u64,
        };
        sqlx::query(
            "INSERT INTO mall_bargain_record
             (id,activity_id,member_id,current_price_cents,help_count,status,
              expire_at_unix_ms,order_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,NULL,$8,$8)",
        )
        .bind(&record.id)
        .bind(&record.activity_id)
        .bind(&record.member_id)
        .bind(record.current_price_cents)
        .bind(record.help_count)
        .bind(&record.status)
        .bind(record.expire_at_unix_ms as i64)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        load_bargain_view(self.pool(), record).await
    }

    async fn help_bargain(
        &self,
        tenant_id: &str,
        helper_member_id: &str,
        record_id: &str,
    ) -> CommerceResult<BargainRecordView> {
        let now = now_ms();
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let record_row = sqlx::query("SELECT * FROM mall_bargain_record WHERE id=$1 FOR UPDATE")
            .bind(record_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let mut record = bargain_record_from(&record_row);
        if record.status == "in_progress" && now > record.expire_at_unix_ms as i64 {
            sqlx::query(
                "UPDATE mall_bargain_record SET status='failed', updated_at_unix_ms=$2 WHERE id=$1",
            )
            .bind(record_id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            record.status = "failed".into();
        }
        if record.status != "in_progress" {
            return Err(CommerceError::Conflict("bargain is not in progress".into()));
        }
        if record.member_id == helper_member_id {
            return Err(CommerceError::Conflict(
                "cannot help your own bargain".into(),
            ));
        }
        let activity_row = sqlx::query("SELECT * FROM mall_bargain_activity WHERE id=$1")
            .bind(&record.activity_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let activity = bargain_activity_from(&activity_row);
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        if record.help_count >= activity.help_max_count {
            return Err(CommerceError::Conflict("bargain help limit reached".into()));
        }
        let reduce = bargain_reduce_amount(record_id, helper_member_id, &activity)
            .min(record.current_price_cents - activity.floor_price_cents);
        if reduce <= 0 {
            return Err(CommerceError::Conflict(
                "bargain already at floor price".into(),
            ));
        }
        sqlx::query(
            "INSERT INTO mall_bargain_help
             (id,record_id,helper_member_id,reduce_cents,created_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(id("bhlp"))
        .bind(record_id)
        .bind(helper_member_id)
        .bind(reduce)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("duplicate") => {
                CommerceError::Conflict("already helped this bargain".into())
            }
            other => map_err(other),
        })?;
        record.current_price_cents -= reduce;
        record.help_count += 1;
        if record.current_price_cents <= activity.floor_price_cents {
            record.current_price_cents = activity.floor_price_cents;
            record.status = "success".into();
        }
        record.updated_at_unix_ms = now as u64;
        sqlx::query(
            "UPDATE mall_bargain_record
             SET current_price_cents=$2, help_count=$3, status=$4, updated_at_unix_ms=$5
             WHERE id=$1",
        )
        .bind(record_id)
        .bind(record.current_price_cents)
        .bind(record.help_count)
        .bind(&record.status)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        load_bargain_view(self.pool(), record).await
    }

    async fn bargain_record(&self, record_id: &str) -> CommerceResult<BargainRecordView> {
        let now = now_ms();
        sqlx::query(
            "UPDATE mall_bargain_record SET status='failed', updated_at_unix_ms=$2
             WHERE id=$1 AND status='in_progress' AND expire_at_unix_ms < $2",
        )
        .bind(record_id)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_bargain_record WHERE id=$1")
            .bind(record_id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        load_bargain_view(self.pool(), bargain_record_from(&row)).await
    }

    async fn list_bargain_records(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
    ) -> CommerceResult<Vec<BargainRecordView>> {
        let now = now_ms();
        sqlx::query(
            "UPDATE mall_bargain_record SET status='failed', updated_at_unix_ms=$1
             WHERE status='in_progress' AND expire_at_unix_ms < $1",
        )
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        let rows = sqlx::query(
            "SELECT r.* FROM mall_bargain_record r
             JOIN mall_bargain_activity a ON a.id = r.activity_id
             WHERE ($1::text IS NULL OR a.tenant_id IS NULL OR a.tenant_id=$1)
               AND ($2::text IS NULL OR r.member_id=$2)
             ORDER BY r.created_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(load_bargain_view(self.pool(), bargain_record_from(&row)).await?);
        }
        Ok(out)
    }

    async fn claim_bargain_order(
        &self,
        record_id: &str,
        member_id: &str,
        order_id: &str,
    ) -> CommerceResult<BargainRecordView> {
        let now = now_ms();
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_bargain_record WHERE id=$1 FOR UPDATE")
            .bind(record_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let record = bargain_record_from(&row);
        if record.member_id != member_id {
            return Err(CommerceError::NotFound);
        }
        if record.status != "success" {
            return Err(CommerceError::Conflict("bargain is not successful".into()));
        }
        if let Some(existing) = record.order_id.as_deref() {
            if existing == order_id {
                drop(tx);
                return self.bargain_record(record_id).await;
            }
            return Err(CommerceError::Conflict("bargain already ordered".into()));
        }
        sqlx::query(
            "UPDATE mall_bargain_record SET order_id=$2, status='ordered', updated_at_unix_ms=$3
             WHERE id=$1",
        )
        .bind(record_id)
        .bind(order_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        self.bargain_record(record_id).await
    }

    async fn list_points_activities(&self) -> CommerceResult<Vec<PointsActivity>> {
        let rows =
            sqlx::query("SELECT * FROM mall_points_activity ORDER BY created_at_unix_ms DESC")
                .fetch_all(self.pool())
                .await
                .map_err(map_err)?;
        Ok(rows.iter().map(points_activity_from).collect())
    }

    async fn upsert_points_activity(
        &self,
        mut activity: PointsActivity,
    ) -> CommerceResult<PointsActivity> {
        activity.name = activity.name.trim().to_string();
        if activity.name.is_empty() || activity.sku_id.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "points activity needs name and sku".into(),
            ));
        }
        if activity.points_cost <= 0
            || activity.stock < 0
            || activity.total_stock <= 0
            || activity.stock > activity.total_stock
            || activity.per_member_limit <= 0
        {
            return Err(CommerceError::Invalid("invalid points activity".into()));
        }
        if !matches!(activity.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid(
                "invalid points activity status".into(),
            ));
        }
        let now = now_ms();
        if activity.id.is_empty() {
            activity.id = id("pts");
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let sku_exists = sqlx::query("SELECT 1 FROM mall_sku WHERE id=$1")
            .bind(&activity.sku_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .is_some();
        if !sku_exists {
            return Err(CommerceError::Invalid("unknown sku".into()));
        }
        let created =
            sqlx::query("SELECT created_at_unix_ms FROM mall_points_activity WHERE id=$1")
                .bind(&activity.id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .map(|row| row.get::<i64, _>("created_at_unix_ms"))
                .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_points_activity
             (id,name,sku_id,points_cost,stock,total_stock,per_member_limit,status,
              tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, sku_id=EXCLUDED.sku_id,
               points_cost=EXCLUDED.points_cost, stock=EXCLUDED.stock,
               total_stock=EXCLUDED.total_stock,
               per_member_limit=EXCLUDED.per_member_limit,
               status=EXCLUDED.status, tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&activity.id)
        .bind(&activity.name)
        .bind(&activity.sku_id)
        .bind(activity.points_cost)
        .bind(activity.stock)
        .bind(activity.total_stock)
        .bind(activity.per_member_limit)
        .bind(&activity.status)
        .bind(&activity.tenant_id)
        .bind(created)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        activity.created_at_unix_ms = created as u64;
        activity.updated_at_unix_ms = now as u64;
        Ok(activity)
    }

    async fn redeem_points(
        &self,
        tenant_id: &str,
        member_id: &str,
        activity_id: &str,
        checkout_no: &str,
        address: Value,
        remark: Option<String>,
    ) -> CommerceResult<OrderView> {
        if checkout_no.trim().is_empty() {
            return Err(CommerceError::Invalid("checkout_no required".into()));
        }
        let activity_row = sqlx::query("SELECT * FROM mall_points_activity WHERE id=$1")
            .bind(activity_id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let activity = points_activity_from(&activity_row);
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        let order = self
            .place_order(
                CheckoutRequest {
                    checkout_no: checkout_no.to_string(),
                    buyer_id: member_id.to_string(),
                    items: vec![CheckoutLine {
                        sku_id: activity.sku_id.clone(),
                        quantity: 1,
                    }],
                    address,
                    remark,
                    tenant_id: Some(tenant_id.to_string()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: Some(CheckoutPromotion {
                        kind: "points".into(),
                        source_id: activity_id.to_string(),
                        sku_id: activity.sku_id.clone(),
                        unit_price_cents: 0,
                        free_shipping: true,
                    }),
                },
                None,
            )
            .await?
            .into_iter()
            .next()
            .ok_or(CommerceError::NotFound)?;
        if !promotion_order_matches(&order, &activity.sku_id, 0) || order.order.payable_cents != 0 {
            return Err(CommerceError::Conflict(
                "checkout_no already belongs to another order".into(),
            ));
        }
        if !matches!(order.order.status.as_str(), "pending_payment" | "paid") {
            return Err(CommerceError::Conflict(
                "points order is not payable".into(),
            ));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let deduct =
            deduct_points_tx(&mut tx, tenant_id, member_id, activity_id, &order.order.id).await;
        let deducted = match deduct {
            Ok(deducted) => deducted,
            Err(error) => {
                drop(tx);
                let _ = self
                    .cancel_order(&order.order.id, "system:points", Some("points unavailable"))
                    .await;
                return Err(error);
            }
        };
        tx.commit().await.map_err(map_err)?;
        if !deducted {
            return Ok(order);
        }
        let paid = self
            .mark_paid(PaidOrder {
                order_id: order.order.id.clone(),
                provider: "points".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: order.order.payable_cents,
                actor: Some(member_id.to_string()),
            })
            .await;
        match paid {
            Ok(paid) => Ok(paid),
            Err(error) => {
                let _ = restore_points(
                    self.pool(),
                    tenant_id,
                    member_id,
                    activity_id,
                    &order.order.id,
                    activity.points_cost,
                )
                .await;
                let _ = self
                    .cancel_order(
                        &order.order.id,
                        "system:points",
                        Some("points payment failed"),
                    )
                    .await;
                Err(error)
            }
        }
    }
}

fn group_activity_from(row: &sqlx::postgres::PgRow) -> GroupActivity {
    GroupActivity {
        id: row.get("id"),
        name: row.get("name"),
        sku_id: row.get("sku_id"),
        group_price_cents: row.get("group_price_cents"),
        required_members: row.get("required_members"),
        limit_per_member: row.get("limit_per_member"),
        duration_hours: row.get("duration_hours"),
        starts_at_unix_ms: row.get::<i64, _>("starts_at_unix_ms") as u64,
        ends_at_unix_ms: row.get::<i64, _>("ends_at_unix_ms") as u64,
        status: row.get("status"),
        tenant_id: row.get("tenant_id"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn group_record_from(row: &sqlx::postgres::PgRow) -> GroupRecord {
    GroupRecord {
        id: row.get("id"),
        activity_id: row.get("activity_id"),
        leader_member_id: row.get("leader_member_id"),
        user_count: row.get("user_count"),
        required_members: row.get("required_members"),
        status: row.get("status"),
        expire_at_unix_ms: row.get::<i64, _>("expire_at_unix_ms") as u64,
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn group_member_from(row: &sqlx::postgres::PgRow) -> GroupMember {
    GroupMember {
        record_id: row.get("record_id"),
        member_id: row.get("member_id"),
        order_id: row.get("order_id"),
        joined_at_unix_ms: row.get::<i64, _>("joined_at_unix_ms") as u64,
    }
}

async fn load_group_view(
    pool: &sqlx::PgPool,
    record: GroupRecord,
) -> CommerceResult<GroupRecordView> {
    let activity_row = sqlx::query("SELECT * FROM mall_group_activity WHERE id=$1")
        .bind(&record.activity_id)
        .fetch_optional(pool)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
    let members = sqlx::query(
        "SELECT * FROM mall_group_member WHERE record_id=$1 ORDER BY joined_at_unix_ms",
    )
    .bind(&record.id)
    .fetch_all(pool)
    .await
    .map_err(map_err)?;
    Ok(GroupRecordView {
        activity: group_activity_from(&activity_row),
        members: members.iter().map(group_member_from).collect(),
        record,
    })
}

fn bargain_activity_from(row: &sqlx::postgres::PgRow) -> BargainActivity {
    BargainActivity {
        id: row.get("id"),
        name: row.get("name"),
        sku_id: row.get("sku_id"),
        first_price_cents: row.get("first_price_cents"),
        floor_price_cents: row.get("floor_price_cents"),
        min_reduce_cents: row.get("min_reduce_cents"),
        max_reduce_cents: row.get("max_reduce_cents"),
        help_max_count: row.get("help_max_count"),
        duration_hours: row.get("duration_hours"),
        starts_at_unix_ms: row.get::<i64, _>("starts_at_unix_ms") as u64,
        ends_at_unix_ms: row.get::<i64, _>("ends_at_unix_ms") as u64,
        status: row.get("status"),
        tenant_id: row.get("tenant_id"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn bargain_record_from(row: &sqlx::postgres::PgRow) -> BargainRecord {
    BargainRecord {
        id: row.get("id"),
        activity_id: row.get("activity_id"),
        member_id: row.get("member_id"),
        current_price_cents: row.get("current_price_cents"),
        help_count: row.get("help_count"),
        status: row.get("status"),
        expire_at_unix_ms: row.get::<i64, _>("expire_at_unix_ms") as u64,
        order_id: row.get("order_id"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn bargain_help_from(row: &sqlx::postgres::PgRow) -> BargainHelp {
    BargainHelp {
        record_id: row.get("record_id"),
        helper_member_id: row.get("helper_member_id"),
        reduce_cents: row.get("reduce_cents"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
    }
}

fn bargain_reduce_amount(record_id: &str, helper_id: &str, activity: &BargainActivity) -> i64 {
    let range = activity.max_reduce_cents - activity.min_reduce_cents + 1;
    if range <= 1 {
        return activity.min_reduce_cents;
    }
    let mut hash: u64 = 1469598103934665603;
    for byte in record_id.bytes().chain(helper_id.bytes()) {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    activity.min_reduce_cents + (hash % range as u64) as i64
}

async fn load_bargain_view(
    pool: &sqlx::PgPool,
    record: BargainRecord,
) -> CommerceResult<BargainRecordView> {
    let activity_row = sqlx::query("SELECT * FROM mall_bargain_activity WHERE id=$1")
        .bind(&record.activity_id)
        .fetch_optional(pool)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
    let helps = sqlx::query(
        "SELECT * FROM mall_bargain_help WHERE record_id=$1 ORDER BY created_at_unix_ms",
    )
    .bind(&record.id)
    .fetch_all(pool)
    .await
    .map_err(map_err)?;
    Ok(BargainRecordView {
        activity: bargain_activity_from(&activity_row),
        helps: helps.iter().map(bargain_help_from).collect(),
        record,
    })
}

fn points_activity_from(row: &sqlx::postgres::PgRow) -> PointsActivity {
    PointsActivity {
        id: row.get("id"),
        name: row.get("name"),
        sku_id: row.get("sku_id"),
        points_cost: row.get("points_cost"),
        stock: row.get("stock"),
        total_stock: row.get("total_stock"),
        per_member_limit: row.get("per_member_limit"),
        status: row.get("status"),
        tenant_id: row.get("tenant_id"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

async fn deduct_points_tx(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: &str,
    member_id: &str,
    activity_id: &str,
    order_id: &str,
) -> CommerceResult<bool> {
    let activity_row = sqlx::query("SELECT * FROM mall_points_activity WHERE id=$1 FOR UPDATE")
        .bind(activity_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
    let activity = points_activity_from(&activity_row);
    if activity.status != "active" || activity.stock <= 0 {
        return Err(CommerceError::Conflict(
            "points activity is not available".into(),
        ));
    }
    let existing = sqlx::query("SELECT activity_id FROM mall_points_redeem WHERE order_id=$1")
        .bind(order_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(map_err)?;
    if let Some(existing) = existing {
        if existing.get::<String, _>("activity_id") != activity_id {
            return Err(CommerceError::Conflict(
                "order belongs to another points activity".into(),
            ));
        }
        return Ok(false);
    }
    let account = sqlx::query(
        "SELECT points FROM mall_member_account
         WHERE tenant_id=$1 AND member_id=$2 FOR UPDATE",
    )
    .bind(tenant_id)
    .bind(member_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_err)?
    .ok_or_else(|| CommerceError::Conflict("insufficient points".into()))?;
    if account.get::<i64, _>("points") < activity.points_cost {
        return Err(CommerceError::Conflict("insufficient points".into()));
    }
    let redeemed: i64 = sqlx::query(
        "SELECT COUNT(*) AS count FROM mall_points_redeem
         WHERE tenant_id=$1 AND member_id=$2 AND activity_id=$3",
    )
    .bind(tenant_id)
    .bind(member_id)
    .bind(activity_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(map_err)?
    .get("count");
    if redeemed >= activity.per_member_limit as i64 {
        return Err(CommerceError::Conflict(
            "points activity member limit reached".into(),
        ));
    }
    let inserted = sqlx::query(
        "INSERT INTO mall_points_redeem
         (id,activity_id,tenant_id,member_id,order_id,points,created_at_unix_ms)
         VALUES ($1,$2,$3,$4,$5,$6,$7)
         ON CONFLICT (order_id) DO NOTHING",
    )
    .bind(id("prd"))
    .bind(activity_id)
    .bind(tenant_id)
    .bind(member_id)
    .bind(order_id)
    .bind(activity.points_cost)
    .bind(now_ms())
    .execute(&mut **tx)
    .await
    .map_err(map_err)?
    .rows_affected();
    if inserted == 0 {
        return Ok(false);
    }
    let deducted = sqlx::query(
        "UPDATE mall_member_account
         SET points=points-$3, version=version+1, updated_at_unix_ms=$4
         WHERE tenant_id=$1 AND member_id=$2 AND points >= $3",
    )
    .bind(tenant_id)
    .bind(member_id)
    .bind(activity.points_cost)
    .bind(now_ms())
    .execute(&mut **tx)
    .await
    .map_err(map_err)?
    .rows_affected();
    if deducted == 0 {
        return Err(CommerceError::Conflict("insufficient points".into()));
    }
    let stock = sqlx::query(
        "UPDATE mall_points_activity
         SET stock=stock-1, updated_at_unix_ms=$2 WHERE id=$1 AND stock > 0",
    )
    .bind(activity_id)
    .bind(now_ms())
    .execute(&mut **tx)
    .await
    .map_err(map_err)?
    .rows_affected();
    if stock == 0 {
        return Err(CommerceError::Conflict(
            "points activity is not available".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO mall_member_ledger
         (id,tenant_id,member_id,kind,growth_delta,points_delta,order_id,note,created_at_unix_ms)
         VALUES ($1,$2,$3,'points_redeem',0,$4,$5,$6,$7)",
    )
    .bind(id("mlg"))
    .bind(tenant_id)
    .bind(member_id)
    .bind(-activity.points_cost)
    .bind(order_id)
    .bind(&activity.name)
    .bind(now_ms())
    .execute(&mut **tx)
    .await
    .map_err(map_err)?;
    Ok(true)
}

async fn restore_points(
    pool: &sqlx::PgPool,
    tenant_id: &str,
    member_id: &str,
    activity_id: &str,
    order_id: &str,
    points_cost: i64,
) -> CommerceResult<()> {
    let mut tx = pool.begin().await.map_err(map_err)?;
    let deleted = sqlx::query("DELETE FROM mall_points_redeem WHERE order_id=$1")
        .bind(order_id)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?
        .rows_affected();
    if deleted == 0 {
        tx.commit().await.map_err(map_err)?;
        return Ok(());
    }
    sqlx::query(
        "UPDATE mall_member_account
         SET points=points+$3, version=version+1, updated_at_unix_ms=$4
         WHERE tenant_id=$1 AND member_id=$2",
    )
    .bind(tenant_id)
    .bind(member_id)
    .bind(points_cost)
    .bind(now_ms())
    .execute(&mut *tx)
    .await
    .map_err(map_err)?;
    sqlx::query("UPDATE mall_points_activity SET stock=stock+1, updated_at_unix_ms=$2 WHERE id=$1")
        .bind(activity_id)
        .bind(now_ms())
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
    sqlx::query("DELETE FROM mall_member_ledger WHERE order_id=$1 AND kind='points_redeem'")
        .bind(order_id)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
    tx.commit().await.map_err(map_err)?;
    Ok(())
}
