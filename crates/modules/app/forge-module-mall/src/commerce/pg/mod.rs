//! PostgreSQL commerce store (feature `postgres`).

#![cfg(feature = "postgres")]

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
         VALUES ($1,$2) ON CONFLICT (tenant_id, tenant_product_id, member_id) DO NOTHING",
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

mod merchant;
mod catalog;
mod ordering;
mod aftersale;
mod cart;
mod marketing;
mod membership;
mod review;
mod settlement;










impl CommerceStore for PgCommerceStore {}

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
