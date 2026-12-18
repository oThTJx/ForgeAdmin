//! Commerce domain: merchants, catalog, inventory, orders, refunds, settlements.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod aftersale;
pub mod memory;
pub mod ordering;
#[cfg(feature = "postgres")]
pub mod pg;
pub mod service;

pub use memory::MemoryCommerceStore;
#[cfg(feature = "postgres")]
pub use pg::PgCommerceStore;
pub use service::MallService;

pub type Money = i64;

/// Unpaid orders are cancelled after this window.
pub const ORDER_PAYMENT_TTL_MS: u64 = 30 * 60 * 1000;

pub fn default_currency() -> String {
    "CNY".into()
}

pub fn validate_currency(raw: &str) -> CommerceResult<String> {
    let currency = raw.trim().to_ascii_uppercase();
    if currency.len() != 3 || !currency.bytes().all(|byte| byte.is_ascii_uppercase()) {
        return Err(CommerceError::Invalid(
            "currency must be three letters".into(),
        ));
    }
    Ok(currency)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MallMode {
    Single,
    Multi,
}

impl MallMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "single" => Some(Self::Single),
            "multi" => Some(Self::Multi),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum CommerceError {
    #[error("not found")]
    NotFound,
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("storage: {0}")]
    Storage(String),
}

#[cfg(feature = "postgres")]
impl From<sqlx::Error> for CommerceError {
    fn from(err: sqlx::Error) -> Self {
        Self::Storage(err.to_string())
    }
}

pub type CommerceResult<T> = Result<T, CommerceError>;

#[async_trait]
pub trait MallNotifier: Send + Sync {
    async fn notify_order(
        &self,
        tenant_id: &str,
        member_id: &str,
        title: &str,
        body: &str,
        link: Option<&str>,
    ) -> Result<(), String>;
}

#[async_trait]
pub trait RefundGateway: Send + Sync {
    async fn refund(
        &self,
        tenant_id: &str,
        attempt_id: &str,
        amount_cents: Money,
        idempotency_key: &str,
        reason: Option<&str>,
    ) -> Result<(), String>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Merchant {
    pub id: String,
    pub name: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact_phone: Option<String>,
    pub commission_bps: i32,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupActivity {
    pub id: String,
    pub name: String,
    pub sku_id: String,
    pub group_price_cents: Money,
    pub required_members: i32,
    pub limit_per_member: i32,
    pub duration_hours: i64,
    pub starts_at_unix_ms: u64,
    pub ends_at_unix_ms: u64,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupMember {
    pub record_id: String,
    pub member_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_id: Option<String>,
    pub joined_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupRecord {
    pub id: String,
    pub activity_id: String,
    pub leader_member_id: String,
    pub user_count: i32,
    pub required_members: i32,
    pub status: String,
    pub expire_at_unix_ms: u64,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupRecordView {
    pub record: GroupRecord,
    pub activity: GroupActivity,
    pub members: Vec<GroupMember>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BargainActivity {
    pub id: String,
    pub name: String,
    pub sku_id: String,
    pub first_price_cents: Money,
    pub floor_price_cents: Money,
    pub min_reduce_cents: Money,
    pub max_reduce_cents: Money,
    pub help_max_count: i32,
    pub duration_hours: i64,
    pub starts_at_unix_ms: u64,
    pub ends_at_unix_ms: u64,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BargainHelp {
    pub record_id: String,
    pub helper_member_id: String,
    pub reduce_cents: Money,
    pub created_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BargainRecord {
    pub id: String,
    pub activity_id: String,
    pub member_id: String,
    pub current_price_cents: Money,
    pub help_count: i32,
    pub status: String,
    pub expire_at_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_id: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BargainRecordView {
    pub record: BargainRecord,
    pub activity: BargainActivity,
    pub helps: Vec<BargainHelp>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PointsActivity {
    pub id: String,
    pub name: String,
    pub sku_id: String,
    pub points_cost: i64,
    pub stock: i32,
    pub total_stock: i32,
    pub per_member_limit: i32,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PointsRedeem {
    pub id: String,
    pub activity_id: String,
    pub tenant_id: String,
    pub member_id: String,
    pub order_id: String,
    pub points: i64,
    pub created_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlashSaleItem {
    pub id: String,
    pub sale_id: String,
    pub sku_id: String,
    pub price_cents: Money,
    pub quota: i32,
    pub sold: i32,
    pub limit_per_member: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlashSale {
    pub id: String,
    pub name: String,
    pub starts_at_unix_ms: u64,
    pub ends_at_unix_ms: u64,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
    #[serde(default)]
    pub items: Vec<FlashSaleItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FullReduction {
    pub id: String,
    pub name: String,
    pub threshold_cents: Money,
    pub discount_cents: Money,
    #[serde(default = "default_currency")]
    pub currency: String,
    pub starts_at_unix_ms: u64,
    pub ends_at_unix_ms: u64,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberLevel {
    pub id: String,
    pub name: String,
    pub min_growth: i64,
    /// Off the order subtotal, in basis points.
    pub discount_bps: i32,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberAccount {
    pub tenant_id: String,
    pub member_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_id: Option<String>,
    pub growth: i64,
    pub points: i64,
    pub version: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberAccountView {
    pub account: MemberAccount,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<MemberLevel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberLedgerEntry {
    pub id: String,
    pub tenant_id: String,
    pub member_id: String,
    pub kind: String,
    pub growth_delta: i64,
    pub points_delta: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub created_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SigninResult {
    pub points_awarded: i64,
    pub streak: i64,
    pub account: MemberAccountView,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Brand {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_url: Option<String>,
    pub sort: i32,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FreightTemplate {
    pub id: String,
    pub name: String,
    pub base_cents: Money,
    /// Orders at or above this subtotal ship free; `0` disables the threshold.
    pub free_over_cents: Money,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub name: String,
    pub sort: i32,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Product {
    pub id: String,
    pub merchant_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freight_template_id: Option<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub images: Vec<String>,
    pub status: String,
    pub sort: i32,
    pub sales: i64,
    #[serde(default)]
    pub tax_bps: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub deleted: bool,
    pub version: u64,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sku {
    pub id: String,
    pub product_id: String,
    pub merchant_id: String,
    pub code: String,
    #[serde(default)]
    pub spec: Value,
    pub price_cents: Money,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compare_at_cents: Option<Money>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_cents: Option<Money>,
    pub stock: i64,
    pub reserved: i64,
    pub status: String,
    pub version: u64,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProductView {
    #[serde(flatten)]
    pub product: Product,
    #[serde(default)]
    pub skus: Vec<Sku>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InventoryLedger {
    pub id: String,
    pub sku_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_id: Option<String>,
    pub delta_stock: i64,
    pub delta_reserved: i64,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    pub created_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Order {
    pub id: String,
    pub order_no: String,
    pub checkout_no: String,
    pub merchant_id: String,
    pub buyer_id: String,
    pub status: String,
    pub payment_status: String,
    pub fulfillment_status: String,
    pub total_cents: Money,
    pub discount_cents: Money,
    #[serde(default)]
    pub member_discount_cents: Money,
    #[serde(default)]
    pub points_discount_cents: Money,
    pub shipping_cents: Money,
    pub tax_cents: Money,
    #[serde(default = "default_currency")]
    pub currency: String,
    pub payable_cents: Money,
    pub paid_cents: Money,
    pub refunded_cents: Money,
    pub address: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remark: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub version: u64,
    pub created_at_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paid_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shipped_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled_at_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderItem {
    pub id: String,
    pub order_id: String,
    pub product_id: String,
    pub sku_id: String,
    pub product_title: String,
    pub sku_code: String,
    #[serde(default)]
    pub spec: Value,
    pub unit_price_cents: Money,
    pub quantity: i32,
    pub total_cents: Money,
    #[serde(default)]
    pub tax_cents: Money,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flash_sale_id: Option<String>,
    pub refunded_quantity: i32,
    pub created_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderEvent {
    pub id: String,
    pub order_id: String,
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub created_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentRecord {
    pub id: String,
    pub order_id: String,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    pub amount_cents: Money,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_no: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway_attempt_id: Option<String>,
    pub paid_at_unix_ms: u64,
    pub created_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Shipment {
    pub id: String,
    pub order_id: String,
    pub carrier: String,
    pub tracking_no: String,
    pub status: String,
    pub shipped_at_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_at_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShipmentEvent {
    pub id: String,
    pub shipment_id: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub occurred_at_unix_ms: u64,
    pub created_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Refund {
    pub id: String,
    pub order_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_item_id: Option<String>,
    pub amount_cents: Money,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity: Option<i32>,
    pub reason: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub created_at_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderView {
    #[serde(flatten)]
    pub order: Order,
    #[serde(default)]
    pub items: Vec<OrderItem>,
    #[serde(default)]
    pub events: Vec<OrderEvent>,
    #[serde(default)]
    pub payments: Vec<PaymentRecord>,
    #[serde(default)]
    pub shipments: Vec<Shipment>,
    #[serde(default)]
    pub refunds: Vec<Refund>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MerchantLedgerEntry {
    pub id: String,
    pub merchant_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_id: Option<String>,
    pub kind: String,
    pub amount_cents: Money,
    pub settled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement_id: Option<String>,
    pub created_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settlement {
    pub id: String,
    pub merchant_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub period_start: String,
    pub period_end: String,
    pub gross_cents: Money,
    pub commission_cents: Money,
    pub refund_cents: Money,
    pub net_cents: Money,
    pub status: String,
    pub created_at_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paid_at_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Coupon {
    pub id: String,
    pub code: String,
    pub name: String,
    /// `fixed` (value is cents) or `percent` (value is basis points).
    pub kind: String,
    pub value: i64,
    pub min_spend_cents: Money,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_discount_cents: Option<Money>,
    pub starts_at_unix_ms: u64,
    pub ends_at_unix_ms: u64,
    pub total_quota: i32,
    pub per_member_limit: i32,
    pub used_count: i32,
    pub status: String,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

impl Coupon {
    pub fn discount(&self, subtotal: Money, now_ms: u64) -> CommerceResult<Money> {
        if self.status != "active" {
            return Err(CommerceError::Conflict("coupon is not active".into()));
        }
        if now_ms < self.starts_at_unix_ms || now_ms > self.ends_at_unix_ms {
            return Err(CommerceError::Conflict(
                "coupon is outside its window".into(),
            ));
        }
        if subtotal < self.min_spend_cents {
            return Err(CommerceError::Conflict(
                "coupon minimum spend not met".into(),
            ));
        }
        let discount = match self.kind.as_str() {
            "fixed" => self.value,
            "percent" => subtotal.saturating_mul(self.value) / 10_000,
            _ => return Err(CommerceError::Invalid("invalid coupon kind".into())),
        };
        let discount = self
            .max_discount_cents
            .map(|cap| discount.min(cap))
            .unwrap_or(discount);
        Ok(discount.clamp(0, subtotal))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CouponClaim {
    pub id: String,
    pub coupon_id: String,
    pub tenant_id: String,
    pub member_id: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_id: Option<String>,
    pub claimed_at_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_at_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CouponClaimView {
    pub claim: CouponClaim,
    pub coupon: Coupon,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SalesReportRow {
    pub period: String,
    pub merchant_id: String,
    pub currency: String,
    pub orders: i64,
    pub gross_cents: Money,
    pub paid_cents: Money,
    pub refunded_cents: Money,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReturnRequest {
    pub id: String,
    pub order_id: String,
    pub order_item_id: String,
    pub tenant_id: String,
    pub member_id: String,
    pub quantity: i32,
    pub reason: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspection_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refund_id: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Review {
    pub id: String,
    pub product_id: String,
    pub order_item_id: String,
    pub tenant_id: String,
    pub member_id: String,
    pub rating: i32,
    pub content: String,
    #[serde(default)]
    pub images: Vec<String>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvoiceRequest {
    pub id: String,
    pub order_id: String,
    pub tenant_id: String,
    pub member_id: String,
    pub kind: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tax_no: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invoice_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CartItemView {
    pub id: String,
    pub sku_id: String,
    pub product_id: String,
    pub product_title: String,
    pub sku_code: String,
    #[serde(default)]
    pub spec: Value,
    pub price_cents: Money,
    pub stock: i64,
    pub quantity: i32,
    pub selected: bool,
    pub available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckoutLine {
    pub sku_id: String,
    pub quantity: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckoutPromotion {
    pub kind: String,
    pub source_id: String,
    pub sku_id: String,
    pub unit_price_cents: Money,
    #[serde(default)]
    pub free_shipping: bool,
}

pub(crate) fn promotion_order_matches(
    order: &OrderView,
    sku_id: &str,
    unit_price_cents: Money,
) -> bool {
    order.items.len() == 1
        && order.items[0].sku_id == sku_id
        && order.items[0].quantity == 1
        && order.items[0].unit_price_cents == unit_price_cents
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckoutRequest {
    pub checkout_no: String,
    pub buyer_id: String,
    pub items: Vec<CheckoutLine>,
    #[serde(default)]
    pub address: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remark: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coupon_claim_id: Option<String>,
    #[serde(default)]
    pub points_to_use: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promotion: Option<CheckoutPromotion>,
}

#[derive(Debug, Clone, Default)]
pub struct OrderFilter {
    pub merchant_id: Option<String>,
    pub buyer_id: Option<String>,
    pub status: Option<String>,
    pub checkout_no: Option<String>,
    pub tenant_id: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct ProductFilter {
    pub merchant_id: Option<String>,
    pub category_id: Option<String>,
    pub status: Option<String>,
    pub query: Option<String>,
    pub tenant_id: Option<String>,
    /// Include global (`tenant_id IS NULL`) rows in tenant-scoped reads.
    pub include_global: bool,
    pub on_sale_only: bool,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaidOrder {
    pub order_id: String,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_no: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway_attempt_id: Option<String>,
    pub amount_cents: Money,
    pub actor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShipOrder {
    pub order_id: String,
    pub carrier: String,
    pub tracking_no: String,
    pub actor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefundRequest {
    pub order_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_item_id: Option<String>,
    pub amount_cents: Money,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity: Option<i32>,
    pub reason: String,
    pub actor: Option<String>,
    pub buyer_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefundDecision {
    pub refund_id: String,
    pub approve: bool,
    pub operator: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Extracts canonical region codes from the free-form shipping address JSON.
pub(crate) fn order_region(
    address: &serde_json::Value,
) -> Option<forge_module_mall_api::OrderRegionV1> {
    fn field(address: &serde_json::Value, key: &str) -> Option<String> {
        address
            .get(key)
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    }
    let region = forge_module_mall_api::OrderRegionV1 {
        province_code: field(address, "province_code"),
        city_code: field(address, "city_code"),
        district_code: field(address, "district_code"),
    };
    if region.province_code.is_none()
        && region.city_code.is_none()
        && region.district_code.is_none()
    {
        None
    } else {
        Some(region)
    }
}

/// 商家与默认初始化。
#[async_trait]
pub trait MerchantStore: Send + Sync {
    async fn ensure_defaults(&self) -> CommerceResult<()>;

    async fn list_merchants(&self) -> CommerceResult<Vec<Merchant>>;

    async fn get_merchant(&self, id: &str) -> CommerceResult<Option<Merchant>>;

    async fn upsert_merchant(&self, merchant: Merchant) -> CommerceResult<Merchant>;
}

/// 类目、品牌、运费、商品、库存。
#[async_trait]
pub trait CatalogStore: Send + Sync {
    async fn list_categories(&self) -> CommerceResult<Vec<Category>>;

    async fn upsert_category(&self, category: Category) -> CommerceResult<Category>;

    async fn list_brands(&self) -> CommerceResult<Vec<Brand>>;

    async fn upsert_brand(&self, brand: Brand) -> CommerceResult<Brand>;

    async fn list_freight_templates(&self) -> CommerceResult<Vec<FreightTemplate>>;

    async fn upsert_freight_template(
        &self,
        template: FreightTemplate,
    ) -> CommerceResult<FreightTemplate>;

    async fn list_products(&self, filter: ProductFilter) -> CommerceResult<Vec<ProductView>>;

    async fn count_products(&self, filter: &ProductFilter) -> CommerceResult<u64>;

    async fn get_product(&self, id: &str) -> CommerceResult<Option<ProductView>>;

    async fn upsert_product(
        &self,
        product: Product,
        skus: Vec<Sku>,
        actor: &str,
    ) -> CommerceResult<ProductView>;

    async fn adjust_stock(
        &self,
        sku_id: &str,
        delta: i64,
        reason: &str,
        actor: &str,
    ) -> CommerceResult<Sku>;
}

/// 下单、支付、履约、取消、超时、物流。
#[async_trait]
pub trait OrderingStore: Send + Sync {
    async fn place_order(
        &self,
        request: CheckoutRequest,
        allowed_merchant: Option<&str>,
    ) -> CommerceResult<Vec<OrderView>>;

    async fn list_orders(&self, filter: OrderFilter) -> CommerceResult<Vec<OrderView>>;

    async fn count_orders(&self, filter: &OrderFilter) -> CommerceResult<u64>;

    async fn get_order(&self, id: &str) -> CommerceResult<Option<OrderView>>;

    async fn mark_paid(&self, paid: PaidOrder) -> CommerceResult<OrderView>;

    async fn ship_order(&self, ship: ShipOrder) -> CommerceResult<OrderView>;

    async fn deliver_order(&self, order_id: &str, actor: &str) -> CommerceResult<OrderView>;

    async fn cancel_order(
        &self,
        order_id: &str,
        actor: &str,
        note: Option<&str>,
    ) -> CommerceResult<OrderView>;

    async fn expire_pending_orders(&self, before_unix_ms: u64) -> CommerceResult<usize>;

    async fn list_shipment_events(&self, order_id: &str) -> CommerceResult<Vec<ShipmentEvent>>;

    async fn append_shipment_event(
        &self,
        order_id: &str,
        shipment_id: Option<&str>,
        status: &str,
        description: Option<&str>,
        occurred_at_unix_ms: u64,
    ) -> CommerceResult<ShipmentEvent>;
}

/// 退款与退货。
#[async_trait]
pub trait AftersaleStore: Send + Sync {
    async fn request_refund(&self, request: RefundRequest) -> CommerceResult<Refund>;

    async fn decide_refund(&self, decision: RefundDecision) -> CommerceResult<Refund>;

    async fn list_refunds(&self, status: Option<&str>) -> CommerceResult<Vec<Refund>>;

    async fn request_return(
        &self,
        tenant_id: &str,
        member_id: &str,
        order_item_id: &str,
        quantity: i32,
        reason: &str,
    ) -> CommerceResult<ReturnRequest>;

    async fn list_returns(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
        status: Option<&str>,
    ) -> CommerceResult<Vec<ReturnRequest>>;

    async fn decide_return(
        &self,
        return_id: &str,
        status: &str,
        note: Option<&str>,
        refund_id: Option<&str>,
    ) -> CommerceResult<ReturnRequest>;
}

/// 购物车。
#[async_trait]
pub trait CartStore: Send + Sync {
    async fn list_cart(&self, tenant_id: &str, buyer_id: &str)
        -> CommerceResult<Vec<CartItemView>>;

    async fn upsert_cart_item(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
        quantity: i32,
    ) -> CommerceResult<CartItemView>;

    async fn set_cart_selected(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
        selected: bool,
    ) -> CommerceResult<()>;

    async fn remove_cart_item(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
    ) -> CommerceResult<()>;

    async fn clear_selected_cart(&self, tenant_id: &str, buyer_id: &str) -> CommerceResult<()>;
}

/// 团购、砍价、积分、秒杀、满减、优惠券。
#[async_trait]
pub trait MarketingStore: Send + Sync {
    async fn list_group_activities(&self) -> CommerceResult<Vec<GroupActivity>>;

    async fn upsert_group_activity(&self, activity: GroupActivity)
        -> CommerceResult<GroupActivity>;

    async fn start_group(
        &self,
        tenant_id: &str,
        member_id: &str,
        activity_id: &str,
    ) -> CommerceResult<GroupRecordView>;

    async fn join_group(
        &self,
        tenant_id: &str,
        member_id: &str,
        record_id: &str,
    ) -> CommerceResult<GroupRecordView>;

    async fn group_record(&self, record_id: &str) -> CommerceResult<GroupRecordView>;

    async fn list_group_records(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
    ) -> CommerceResult<Vec<GroupRecordView>>;

    async fn claim_group_order(
        &self,
        record_id: &str,
        member_id: &str,
        order_id: &str,
    ) -> CommerceResult<GroupRecordView>;

    async fn list_bargain_activities(&self) -> CommerceResult<Vec<BargainActivity>>;

    async fn upsert_bargain_activity(
        &self,
        activity: BargainActivity,
    ) -> CommerceResult<BargainActivity>;

    async fn start_bargain(
        &self,
        tenant_id: &str,
        member_id: &str,
        activity_id: &str,
    ) -> CommerceResult<BargainRecordView>;

    async fn help_bargain(
        &self,
        tenant_id: &str,
        helper_member_id: &str,
        record_id: &str,
    ) -> CommerceResult<BargainRecordView>;

    async fn bargain_record(&self, record_id: &str) -> CommerceResult<BargainRecordView>;

    async fn list_bargain_records(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
    ) -> CommerceResult<Vec<BargainRecordView>>;

    async fn claim_bargain_order(
        &self,
        record_id: &str,
        member_id: &str,
        order_id: &str,
    ) -> CommerceResult<BargainRecordView>;

    async fn list_points_activities(&self) -> CommerceResult<Vec<PointsActivity>>;

    async fn upsert_points_activity(
        &self,
        activity: PointsActivity,
    ) -> CommerceResult<PointsActivity>;

    async fn redeem_points(
        &self,
        tenant_id: &str,
        member_id: &str,
        activity_id: &str,
        checkout_no: &str,
        address: Value,
        remark: Option<String>,
    ) -> CommerceResult<OrderView>;

    async fn list_flash_sales(&self) -> CommerceResult<Vec<FlashSale>>;

    async fn upsert_flash_sale(
        &self,
        sale: FlashSale,
        items: Vec<FlashSaleItem>,
    ) -> CommerceResult<FlashSale>;

    async fn list_full_reductions(&self) -> CommerceResult<Vec<FullReduction>>;

    async fn upsert_full_reduction(
        &self,
        reduction: FullReduction,
    ) -> CommerceResult<FullReduction>;

    async fn list_coupons(
        &self,
        tenant_id: Option<&str>,
        include_global: bool,
    ) -> CommerceResult<Vec<Coupon>>;

    async fn upsert_coupon(&self, coupon: Coupon) -> CommerceResult<Coupon>;

    async fn claim_coupon(
        &self,
        tenant_id: &str,
        member_id: &str,
        code: &str,
    ) -> CommerceResult<CouponClaimView>;

    async fn list_member_coupons(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<Vec<CouponClaimView>>;
}

/// 会员等级、账户、流水、签到。
#[async_trait]
pub trait MembershipStore: Send + Sync {
    async fn list_member_levels(&self) -> CommerceResult<Vec<MemberLevel>>;

    async fn upsert_member_level(&self, level: MemberLevel) -> CommerceResult<MemberLevel>;

    async fn member_account(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<MemberAccountView>;

    async fn list_member_accounts(
        &self,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Vec<MemberAccountView>>;

    async fn member_ledger(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<Vec<MemberLedgerEntry>>;

    async fn sign_in(&self, tenant_id: &str, member_id: &str) -> CommerceResult<SigninResult>;
}

/// 评价。
#[async_trait]
pub trait ReviewStore: Send + Sync {
    async fn create_review(
        &self,
        tenant_id: &str,
        member_id: &str,
        order_item_id: &str,
        rating: i32,
        content: &str,
        images: Vec<String>,
    ) -> CommerceResult<Review>;

    async fn list_reviews(
        &self,
        tenant_id: Option<&str>,
        product_id: Option<&str>,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> CommerceResult<Vec<Review>>;

    async fn moderate_review(
        &self,
        review_id: &str,
        status: &str,
        reply: Option<&str>,
    ) -> CommerceResult<Review>;
}

/// 结算、账本、报表、发票。
#[async_trait]
pub trait SettlementStore: Send + Sync {
    async fn sales_report(
        &self,
        tenant_id: Option<&str>,
        from_unix_ms: u64,
        to_unix_ms: u64,
    ) -> CommerceResult<Vec<SalesReportRow>>;

    async fn request_invoice(
        &self,
        tenant_id: &str,
        member_id: &str,
        order_id: &str,
        kind: &str,
        title: &str,
        tax_no: Option<&str>,
        email: Option<&str>,
    ) -> CommerceResult<InvoiceRequest>;

    async fn list_invoices(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
        status: Option<&str>,
    ) -> CommerceResult<Vec<InvoiceRequest>>;

    async fn decide_invoice(
        &self,
        invoice_id: &str,
        status: &str,
        invoice_url: Option<&str>,
        note: Option<&str>,
    ) -> CommerceResult<InvoiceRequest>;

    async fn merchant_ledger(
        &self,
        merchant_id: &str,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Vec<MerchantLedgerEntry>>;

    async fn merchant_balance(
        &self,
        merchant_id: &str,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Money>;

    async fn settle_merchant(
        &self,
        merchant_id: &str,
        period_start: &str,
        period_end: &str,
        actor: &str,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Settlement>;

    async fn list_settlements(
        &self,
        merchant_id: Option<&str>,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Vec<Settlement>>;
}

/// 九个商城端口的聚合门面。
///
/// 路由与应用服务应依赖各自使用的最小端口；此聚合仅用于装配与过渡期调用点。
pub trait CommerceStore:
    MerchantStore
    + CatalogStore
    + OrderingStore
    + AftersaleStore
    + CartStore
    + MarketingStore
    + MembershipStore
    + ReviewStore
    + SettlementStore
{
}
