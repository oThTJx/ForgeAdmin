//! Commerce HTTP: Admin operations + member storefront APIs.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{require_permission as require_perm, CurrentUser, MemberPrincipal};
use forge_kernel::core::{
    attrs_tenant, attrs_tenant_context, permissions_grant, validate_tenant_id,
};
use forge_web_axum::{MemberRouterContribution, RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::commerce::*;

mod aftersale;
mod cart;
mod catalog;
mod marketing;
mod membership;
mod merchant;
mod ordering;
mod review;
mod settlement;

use aftersale::*;
use cart::*;
use catalog::*;
use marketing::*;
use membership::*;
use merchant::*;
use ordering::*;
use review::*;
use settlement::*;

#[derive(Clone)]
pub struct MallHttpState {
    pub service: Arc<MallService>,
    pub audit: SharedAudit,
    pub tenant_scoped: bool,
    pub refund_gateway: Option<Arc<dyn RefundGateway>>,
    pub notifier: Option<Arc<dyn MallNotifier>>,
    /// Product instances whose default merchant/category rows were ensured.
    pub ensured_defaults: Arc<Mutex<BTreeSet<String>>>,
}

async fn ensure_mall_defaults(
    State(state): State<MallHttpState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if let Some(product) = forge_kernel::core::current_tenant_product_id() {
        let should_ensure = state
            .ensured_defaults
            .lock()
            .map(|mut ensured| ensured.insert(product))
            .unwrap_or(true);
        if should_ensure {
            if let Err(error) = state.service.ensure_defaults().await {
                return map(error).into_response();
            }
        }
    }
    next.run(req).await
}

async fn notify_order(state: &MallHttpState, order: &OrderView, title: &str, body: &str) {
    let Some(notifier) = state.notifier.as_ref() else {
        return;
    };
    let Some(tenant) = order.order.tenant_id.as_deref() else {
        return;
    };
    let link = format!("/mall/orders/{}", order.order.id);
    if let Err(error) = notifier
        .notify_order(
            tenant,
            &order.order.buyer_id,
            title,
            body,
            Some(link.as_str()),
        )
        .await
    {
        tracing::warn!(order = %order.order.id, error = %error, "mall notification failed");
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MallAccess {
    Off,
    All,
    Tenant(String),
}

fn mall_access(user: &CurrentUser, tenant_scoped: bool) -> Result<MallAccess, WebError> {
    if !tenant_scoped {
        return Ok(MallAccess::Off);
    }
    if permissions_grant(user.user.permissions.iter().map(String::as_str), "*") {
        return Ok(match attrs_tenant_context(&user.user.attrs) {
            Some(tenant) => MallAccess::Tenant(tenant.to_string()),
            None => MallAccess::All,
        });
    }
    let raw = attrs_tenant(&user.user.attrs)
        .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
    validate_tenant_id(raw)
        .map(MallAccess::Tenant)
        .map_err(|_| WebError::Forbidden("tenant_invalid".into()))
}

/// Row visibility for the calling principal.
///
/// A tenant principal sees exactly the rows stamped with its own tenant. A
/// `NULL` `tenant_id` row is a platform row: it is visible only through the
/// explicit wildcard [`MallAccess::All`] variant, never because the caller's
/// tenant happens to be missing from the row. Treating `NULL` as "visible to
/// everyone" would expose platform rows to every tenant operator.
fn mall_visible(access: &MallAccess, tenant: Option<&str>) -> bool {
    match access {
        MallAccess::Off | MallAccess::All => true,
        MallAccess::Tenant(t) => tenant == Some(t.as_str()),
    }
}

/// Tenant stamped on written rows.
///
/// A tenant-scoped deployment never persists `tenant_id = NULL` for a tenant
/// actor: a principal without a usable tenant claim is rejected instead of
/// silently falling back to a platform-wide row. Global rows stay reachable
/// only for the wildcard [`MallAccess::All`] actor without a tenant context,
/// and a non-tenant-scoped deployment has no tenant dimension at all.
fn write_tenant(user: &CurrentUser, tenant_scoped: bool) -> Result<Option<String>, WebError> {
    if !tenant_scoped {
        return Ok(None);
    }
    if permissions_grant(user.user.permissions.iter().map(String::as_str), "*") {
        return Ok(attrs_tenant_context(&user.user.attrs).map(str::to_string));
    }
    let raw = attrs_tenant(&user.user.attrs)
        .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
    validate_tenant_id(raw)
        .map(Some)
        .map_err(|_| WebError::Forbidden("tenant_invalid".into()))
}

/// Tenant stamped on an update, keeping the owner of an existing row.
fn write_tenant_for(
    user: &CurrentUser,
    tenant_scoped: bool,
    existing: Option<&str>,
) -> Result<Option<String>, WebError> {
    let stamped = write_tenant(user, tenant_scoped)?;
    if stamped.is_none() && tenant_scoped {
        if let Some(tenant) = existing {
            return Ok(Some(tenant.to_string()));
        }
    }
    Ok(stamped)
}

fn tenant_filter(access: &MallAccess) -> Option<String> {
    match access {
        MallAccess::Tenant(t) => Some(t.clone()),
        _ => None,
    }
}

fn map(err: CommerceError) -> WebError {
    match err {
        CommerceError::NotFound => WebError::NotFound,
        CommerceError::Conflict(msg) => WebError::Conflict(msg),
        CommerceError::Invalid(msg) => WebError::BadRequest(msg),
        CommerceError::Forbidden(msg) => WebError::Forbidden(msg),
        CommerceError::Storage(msg) => {
            tracing::error!(error = %msg, "commerce storage failure");
            WebError::Internal("commerce storage error".into())
        }
    }
}

async fn audit(
    sink: &SharedAudit,
    user: &CurrentUser,
    action: &str,
    id: &str,
    detail: Value,
) -> Result<(), WebError> {
    append_audit(
        &**sink,
        Some(&user.user.id),
        "mall",
        Some(id),
        action,
        None,
        Some(detail),
    )
    .await
}

fn page_from_query(params: &std::collections::BTreeMap<String, String>) -> (u64, u64) {
    let page = params
        .get("pagination[page]")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(1)
        .max(1);
    let size = params
        .get("pagination[pageSize]")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    (page, size)
}

fn page_json<T: serde::Serialize>(items: Vec<T>, page: u64, size: u64) -> Value {
    let total = items.len() as u64;
    let start = ((page - 1) * size) as usize;
    let data: Vec<T> = items.into_iter().skip(start).take(size as usize).collect();
    json!({ "data": data, "total": total, "page": page, "pageSize": size })
}

fn page_json_page<T: serde::Serialize>(items: Vec<T>, total: u64, page: u64, size: u64) -> Value {
    json!({ "data": items, "total": total, "page": page, "pageSize": size })
}

// ---------------- Admin ----------------

fn rows_len<T>(rows: &[T]) -> usize {
    rows.len()
}

#[derive(Debug, Deserialize)]
struct MerchantBody {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default = "active_status")]
    status: String,
    #[serde(default)]
    contact_name: Option<String>,
    #[serde(default)]
    contact_phone: Option<String>,
    #[serde(default)]
    commission_bps: i32,
    #[serde(default = "default_currency")]
    currency: String,
}

fn active_status() -> String {
    "active".into()
}

#[derive(Debug, Deserialize)]
struct CategoryBody {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    parent_id: Option<String>,
    name: String,
    #[serde(default)]
    sort: i32,
    #[serde(default = "active_status")]
    status: String,
}

#[derive(Debug, Deserialize)]
struct BrandBody {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    logo_url: Option<String>,
    #[serde(default)]
    sort: i32,
    #[serde(default = "active_status")]
    status: String,
}

#[derive(Debug, Deserialize)]
struct LevelBody {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    min_growth: i64,
    #[serde(default)]
    discount_bps: i32,
    #[serde(default = "active_status")]
    status: String,
}

#[derive(Debug, Deserialize)]
struct FreightBody {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    base_cents: Money,
    #[serde(default)]
    free_over_cents: Money,
    #[serde(default = "active_status")]
    status: String,
}

#[derive(Debug, Deserialize)]
struct ProductBody {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    merchant_id: Option<String>,
    #[serde(default)]
    category_id: Option<String>,
    #[serde(default)]
    brand_id: Option<String>,
    #[serde(default)]
    freight_template_id: Option<String>,
    title: String,
    #[serde(default)]
    subtitle: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    images: Vec<String>,
    #[serde(default = "draft_status")]
    status: String,
    #[serde(default)]
    sort: i32,
    #[serde(default)]
    tax_bps: i32,
    #[serde(default)]
    skus: Vec<SkuBody>,
}

fn draft_status() -> String {
    "draft".into()
}

#[derive(Debug, Deserialize)]
struct SkuBody {
    #[serde(default)]
    id: Option<String>,
    code: String,
    #[serde(default)]
    spec: Value,
    price_cents: Money,
    #[serde(default)]
    compare_at_cents: Option<Money>,
    #[serde(default)]
    cost_cents: Option<Money>,
    #[serde(default)]
    stock: i64,
    #[serde(default = "active_status")]
    status: String,
}

#[derive(Debug, Deserialize)]
struct StatusBody {
    status: String,
}

#[derive(Debug, Deserialize)]
struct StockBody {
    delta: i64,
    #[serde(default = "default_reason")]
    reason: String,
}

fn default_reason() -> String {
    "manual".into()
}

#[derive(Debug, Deserialize)]
struct PayBody {
    #[serde(default = "default_provider")]
    provider: String,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    external_no: Option<String>,
    #[serde(default)]
    amount_cents: Option<Money>,
}

fn default_provider() -> String {
    "manual".into()
}

#[derive(Debug, Deserialize)]
struct ShipBody {
    carrier: String,
    tracking_no: String,
}

#[derive(Debug, Deserialize, Default)]
struct CancelBody {
    #[serde(default)]
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ShipmentEventBody {
    status: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    occurred_at_unix_ms: Option<u64>,
    #[serde(default)]
    shipment_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RefundBody {
    order_id: String,
    #[serde(default)]
    order_item_id: Option<String>,
    amount_cents: Money,
    #[serde(default)]
    quantity: Option<i32>,
    reason: String,
}

#[derive(Debug, Deserialize)]
struct DecisionBody {
    approve: bool,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CouponBody {
    #[serde(default)]
    id: Option<String>,
    code: String,
    name: String,
    kind: String,
    value: i64,
    #[serde(default)]
    min_spend_cents: Money,
    #[serde(default)]
    max_discount_cents: Option<Money>,
    starts_at_unix_ms: u64,
    ends_at_unix_ms: u64,
    #[serde(default)]
    total_quota: i32,
    #[serde(default = "default_per_member_limit")]
    per_member_limit: i32,
    #[serde(default = "active_status")]
    status: String,
    #[serde(default = "default_currency")]
    currency: String,
}

fn default_per_member_limit() -> i32 {
    1
}

#[derive(Debug, Deserialize)]
struct DecideReturnBody {
    status: String,
    #[serde(default)]
    note: Option<String>,
    #[serde(default = "default_true")]
    create_refund: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct ModerateReviewBody {
    status: String,
    #[serde(default)]
    reply: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DecideInvoiceBody {
    status: String,
    #[serde(default)]
    invoice_url: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FullReductionBody {
    #[serde(default)]
    id: Option<String>,
    name: String,
    threshold_cents: Money,
    discount_cents: Money,
    #[serde(default = "default_currency")]
    currency: String,
    #[serde(default)]
    starts_at_unix_ms: u64,
    #[serde(default)]
    ends_at_unix_ms: u64,
    #[serde(default = "active_status")]
    status: String,
}

#[derive(Debug, Deserialize)]
struct FlashItemBody {
    #[serde(default)]
    id: Option<String>,
    sku_id: String,
    price_cents: Money,
    quota: i32,
    #[serde(default = "default_per_member_limit")]
    limit_per_member: i32,
}

#[derive(Debug, Deserialize)]
struct FlashBody {
    #[serde(default)]
    id: Option<String>,
    name: String,
    starts_at_unix_ms: u64,
    ends_at_unix_ms: u64,
    #[serde(default = "active_status")]
    status: String,
    items: Vec<FlashItemBody>,
}

#[derive(Debug, Deserialize)]
struct SettleBody {
    merchant_id: String,
    period_start: String,
    period_end: String,
}

pub fn protected_routes(state: MallHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/mall/merchants")
        .route(Method::POST, "/admin/mall/merchants")
        .route(Method::GET, "/admin/mall/member-levels")
        .route(Method::POST, "/admin/mall/member-levels")
        .route(Method::GET, "/admin/mall/member-accounts")
        .route(
            Method::GET,
            "/admin/mall/member-accounts/{member_id}/ledger",
        )
        .route(Method::GET, "/admin/mall/brands")
        .route(Method::POST, "/admin/mall/brands")
        .route(Method::GET, "/admin/mall/freight-templates")
        .route(Method::POST, "/admin/mall/freight-templates")
        .route(Method::GET, "/admin/mall/categories")
        .route(Method::POST, "/admin/mall/categories")
        .route(Method::GET, "/admin/mall/products")
        .route(Method::POST, "/admin/mall/products")
        .route(Method::GET, "/admin/mall/products/{id}")
        .route(Method::POST, "/admin/mall/products/{id}/status")
        .route(Method::POST, "/admin/mall/inventory/{sku_id}/adjust")
        .route(Method::GET, "/admin/mall/orders")
        .route(Method::GET, "/admin/mall/orders/{id}")
        .route(Method::POST, "/admin/mall/orders/{id}/pay")
        .route(Method::POST, "/admin/mall/orders/{id}/ship")
        .route(Method::POST, "/admin/mall/orders/{id}/deliver")
        .route(Method::POST, "/admin/mall/orders/{id}/cancel")
        .route(Method::GET, "/admin/mall/orders/{id}/shipment-events")
        .route(Method::POST, "/admin/mall/orders/{id}/shipment-events")
        .route(Method::GET, "/admin/mall/refunds")
        .route(Method::POST, "/admin/mall/refunds")
        .route(Method::POST, "/admin/mall/refunds/{id}/decide")
        .route(Method::GET, "/admin/mall/merchants/{id}/balance")
        .route(Method::GET, "/admin/mall/settlements")
        .route(Method::POST, "/admin/mall/settlements")
        .route(Method::GET, "/admin/mall/coupons")
        .route(Method::POST, "/admin/mall/coupons")
        .route(Method::GET, "/admin/mall/flash-sales")
        .route(Method::POST, "/admin/mall/flash-sales")
        .route(Method::GET, "/admin/mall/group-activities")
        .route(Method::POST, "/admin/mall/group-activities")
        .route(Method::GET, "/admin/mall/group-records")
        .route(Method::GET, "/admin/mall/bargain-activities")
        .route(Method::POST, "/admin/mall/bargain-activities")
        .route(Method::GET, "/admin/mall/bargain-records")
        .route(Method::GET, "/admin/mall/points-activities")
        .route(Method::POST, "/admin/mall/points-activities")
        .route(Method::GET, "/admin/mall/full-reductions")
        .route(Method::POST, "/admin/mall/full-reductions")
        .route(Method::GET, "/admin/mall/reviews")
        .route(Method::POST, "/admin/mall/reviews/{id}/moderate")
        .route(Method::GET, "/admin/mall/reports/sales")
        .route(Method::GET, "/admin/mall/returns")
        .route(Method::POST, "/admin/mall/returns/{id}/decide")
        .route(Method::GET, "/admin/mall/invoices")
        .route(Method::POST, "/admin/mall/invoices/{id}/decide");
    let router = Router::new()
        .route(
            "/admin/mall/merchants",
            get(list_merchants).post(upsert_merchant),
        )
        .route(
            "/admin/mall/member-levels",
            get(list_member_levels).post(upsert_member_level),
        )
        .route("/admin/mall/member-accounts", get(list_member_accounts))
        .route(
            "/admin/mall/member-accounts/{member_id}/ledger",
            get(member_account_ledger),
        )
        .route("/admin/mall/brands", get(list_brands).post(upsert_brand))
        .route(
            "/admin/mall/freight-templates",
            get(list_freight_templates).post(upsert_freight_template),
        )
        .route(
            "/admin/mall/categories",
            get(list_categories).post(upsert_category),
        )
        .route(
            "/admin/mall/products",
            get(list_products).post(upsert_product),
        )
        .route("/admin/mall/products/{id}", get(get_product))
        .route("/admin/mall/products/{id}/status", post(set_product_status))
        .route("/admin/mall/inventory/{sku_id}/adjust", post(adjust_stock))
        .route("/admin/mall/orders", get(list_orders))
        .route("/admin/mall/orders/{id}", get(get_order))
        .route("/admin/mall/orders/{id}/pay", post(pay_order))
        .route("/admin/mall/orders/{id}/ship", post(ship_order))
        .route("/admin/mall/orders/{id}/deliver", post(deliver_order))
        .route("/admin/mall/orders/{id}/cancel", post(cancel_order))
        .route(
            "/admin/mall/orders/{id}/shipment-events",
            get(list_shipment_events).post(append_shipment_event),
        )
        .route("/admin/mall/refunds", get(list_refunds).post(create_refund))
        .route("/admin/mall/refunds/{id}/decide", post(decide_refund))
        .route("/admin/mall/merchants/{id}/balance", get(merchant_balance))
        .route(
            "/admin/mall/settlements",
            get(list_settlements).post(settle_merchant),
        )
        .route("/admin/mall/coupons", get(list_coupons).post(upsert_coupon))
        .route(
            "/admin/mall/flash-sales",
            get(list_flash_sales).post(upsert_flash_sale),
        )
        .route(
            "/admin/mall/group-activities",
            get(list_group_activities).post(upsert_group_activity),
        )
        .route("/admin/mall/group-records", get(list_group_records))
        .route(
            "/admin/mall/bargain-activities",
            get(list_bargain_activities).post(upsert_bargain_activity),
        )
        .route("/admin/mall/bargain-records", get(list_bargain_records))
        .route(
            "/admin/mall/points-activities",
            get(list_points_activities).post(upsert_points_activity),
        )
        .route(
            "/admin/mall/full-reductions",
            get(list_full_reductions).post(upsert_full_reduction),
        )
        .route("/admin/mall/reviews", get(list_reviews))
        .route("/admin/mall/reviews/{id}/moderate", post(moderate_review))
        .route("/admin/mall/reports/sales", get(sales_report))
        .route("/admin/mall/returns", get(list_returns))
        .route("/admin/mall/returns/{id}/decide", post(decide_return))
        .route("/admin/mall/invoices", get(list_invoices))
        .route("/admin/mall/invoices/{id}/decide", post(decide_invoice))
        .with_state(state.clone())
        .layer(axum::middleware::from_fn_with_state(
            state,
            ensure_mall_defaults,
        ));
    RouterContribution::new(router, catalog)
}

// ---------------- Member / storefront ----------------

#[derive(Debug, Deserialize)]
struct CheckoutBody {
    checkout_no: String,
    items: Vec<CheckoutLine>,
    #[serde(default)]
    address: Value,
    #[serde(default)]
    remark: Option<String>,
    #[serde(default)]
    coupon_claim_id: Option<String>,
    #[serde(default)]
    points_to_use: i64,
}

#[derive(Debug, Deserialize)]
struct MemberRefundBody {
    order_id: String,
    #[serde(default)]
    order_item_id: Option<String>,
    amount_cents: Money,
    #[serde(default)]
    quantity: Option<i32>,
    reason: String,
}

#[derive(Debug, Deserialize)]
struct CartItemBody {
    sku_id: String,
    quantity: i32,
}

#[derive(Debug, Deserialize)]
struct CartSelectBody {
    selected: bool,
}

#[derive(Debug, Deserialize)]
struct CartCheckoutBody {
    checkout_no: String,
    #[serde(default)]
    address: Value,
    #[serde(default)]
    remark: Option<String>,
    #[serde(default)]
    coupon_claim_id: Option<String>,
    #[serde(default)]
    points_to_use: i64,
}

#[derive(Debug, Deserialize)]
struct ReturnBody {
    order_item_id: String,
    quantity: i32,
    reason: String,
}

#[derive(Debug, Deserialize)]
struct ClaimCouponBody {
    code: String,
}

#[derive(Debug, Deserialize)]
struct ReviewBody {
    order_item_id: String,
    rating: i32,
    content: String,
    #[serde(default)]
    images: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct InvoiceBody {
    order_id: String,
    #[serde(default = "personal_invoice")]
    kind: String,
    title: String,
    #[serde(default)]
    tax_no: Option<String>,
    #[serde(default)]
    email: Option<String>,
}

fn personal_invoice() -> String {
    "personal".into()
}

#[derive(Deserialize)]
struct GroupActivityBody {
    #[serde(default)]
    id: Option<String>,
    name: String,
    sku_id: String,
    group_price_cents: Money,
    required_members: i32,
    #[serde(default = "one_i32")]
    limit_per_member: i32,
    #[serde(default = "day_hours")]
    duration_hours: i64,
    #[serde(default)]
    starts_at_unix_ms: u64,
    #[serde(default)]
    ends_at_unix_ms: u64,
    #[serde(default = "active_status")]
    status: String,
}

#[derive(Deserialize)]
struct BargainActivityBody {
    #[serde(default)]
    id: Option<String>,
    name: String,
    sku_id: String,
    first_price_cents: Money,
    floor_price_cents: Money,
    min_reduce_cents: Money,
    max_reduce_cents: Money,
    help_max_count: i32,
    #[serde(default = "day_hours")]
    duration_hours: i64,
    #[serde(default)]
    starts_at_unix_ms: u64,
    #[serde(default)]
    ends_at_unix_ms: u64,
    #[serde(default = "active_status")]
    status: String,
}

#[derive(Deserialize)]
struct PointsActivityBody {
    #[serde(default)]
    id: Option<String>,
    name: String,
    sku_id: String,
    points_cost: i64,
    stock: i32,
    total_stock: i32,
    #[serde(default = "one_i32")]
    per_member_limit: i32,
    #[serde(default = "active_status")]
    status: String,
}

fn one_i32() -> i32 {
    1
}

fn day_hours() -> i64 {
    24
}

#[derive(Deserialize)]
struct PromotionClaimBody {
    checkout_no: String,
    #[serde(default)]
    address: Value,
    #[serde(default)]
    remark: Option<String>,
}

fn promotion_active(activity_tenant: Option<&str>, tenant_id: &str, status: &str) -> bool {
    status == "active" && (activity_tenant == Some(tenant_id) || activity_tenant.is_none())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn member_routes(state: MallHttpState) -> MemberRouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/mall/categories")
        .route(Method::GET, "/mall/products")
        .route(Method::GET, "/mall/products/{id}")
        .route(Method::GET, "/mall/orders")
        .route(Method::POST, "/mall/orders")
        .route(Method::GET, "/mall/orders/{id}")
        .route(Method::POST, "/mall/orders/{id}/cancel")
        .route(Method::GET, "/mall/orders/{id}/shipment-events")
        .route(Method::POST, "/mall/orders/from-cart")
        .route(Method::POST, "/mall/refunds")
        .route(Method::GET, "/mall/flash-sales")
        .route(Method::GET, "/mall/group-activities")
        .route(Method::POST, "/mall/group-activities/{id}/start")
        .route(Method::GET, "/mall/group-records")
        .route(Method::GET, "/mall/group-records/{id}")
        .route(Method::POST, "/mall/group-records/{id}/join")
        .route(Method::POST, "/mall/group-records/{id}/order")
        .route(Method::GET, "/mall/bargain-activities")
        .route(Method::POST, "/mall/bargain-activities/{id}/start")
        .route(Method::GET, "/mall/bargain-records")
        .route(Method::GET, "/mall/bargain-records/{id}")
        .route(Method::POST, "/mall/bargain-records/{id}/help")
        .route(Method::POST, "/mall/bargain-records/{id}/order")
        .route(Method::GET, "/mall/points-activities")
        .route(Method::POST, "/mall/points-activities/{id}/redeem")
        .route(Method::GET, "/mall/account")
        .route(Method::POST, "/mall/account/signin")
        .route(Method::GET, "/mall/account/ledger")
        .route(Method::GET, "/mall/cart")
        .route(Method::POST, "/mall/cart/items")
        .route(Method::POST, "/mall/cart/items/{sku_id}/select")
        .route(Method::DELETE, "/mall/cart/items/{sku_id}")
        .route(Method::GET, "/mall/coupons")
        .route(Method::POST, "/mall/coupons/claim")
        .route(Method::GET, "/mall/products/{id}/reviews")
        .route(Method::POST, "/mall/reviews")
        .route(Method::GET, "/mall/invoices")
        .route(Method::POST, "/mall/invoices")
        .route(Method::GET, "/mall/returns")
        .route(Method::POST, "/mall/returns");
    let router = Router::new()
        .route("/mall/categories", get(member_categories))
        .route("/mall/products", get(member_products))
        .route("/mall/products/{id}", get(member_product))
        .route("/mall/orders", get(member_orders).post(member_checkout))
        .route("/mall/orders/{id}", get(member_order))
        .route("/mall/orders/{id}/cancel", post(member_cancel))
        .route(
            "/mall/orders/{id}/shipment-events",
            get(member_shipment_events),
        )
        .route("/mall/orders/from-cart", post(member_checkout_cart))
        .route("/mall/refunds", post(member_refund))
        .route("/mall/flash-sales", get(member_flash_sales))
        .route("/mall/group-activities", get(member_group_activities))
        .route(
            "/mall/group-activities/{id}/start",
            post(member_start_group),
        )
        .route("/mall/group-records", get(member_group_records))
        .route("/mall/group-records/{id}", get(member_group_record))
        .route("/mall/group-records/{id}/join", post(member_join_group))
        .route("/mall/group-records/{id}/order", post(member_claim_group))
        .route("/mall/bargain-activities", get(member_bargain_activities))
        .route(
            "/mall/bargain-activities/{id}/start",
            post(member_start_bargain),
        )
        .route("/mall/bargain-records", get(member_bargain_records))
        .route("/mall/bargain-records/{id}", get(member_bargain_record))
        .route("/mall/bargain-records/{id}/help", post(member_help_bargain))
        .route(
            "/mall/bargain-records/{id}/order",
            post(member_claim_bargain),
        )
        .route("/mall/points-activities", get(member_points_activities))
        .route(
            "/mall/points-activities/{id}/redeem",
            post(member_redeem_points),
        )
        .route("/mall/account", get(member_account))
        .route("/mall/account/signin", post(member_signin))
        .route("/mall/account/ledger", get(member_account_ledger_self))
        .route("/mall/cart", get(member_cart))
        .route("/mall/cart/items", post(member_cart_add))
        .route("/mall/cart/items/{sku_id}/select", post(member_cart_select))
        .route("/mall/cart/items/{sku_id}", delete(member_cart_remove))
        .route("/mall/coupons", get(member_coupons))
        .route("/mall/coupons/claim", post(member_claim_coupon))
        .route("/mall/products/{id}/reviews", get(member_product_reviews))
        .route("/mall/reviews", post(member_create_review))
        .route(
            "/mall/invoices",
            get(member_invoices).post(member_request_invoice),
        )
        .route(
            "/mall/returns",
            get(member_returns).post(member_request_return),
        )
        .with_state(state.clone())
        .layer(axum::middleware::from_fn_with_state(
            state,
            ensure_mall_defaults,
        ));
    MemberRouterContribution::new(router, catalog)
}
