//! Commerce HTTP: Admin operations + member storefront APIs.

use std::sync::Arc;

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

#[derive(Clone)]
pub struct MallHttpState {
    pub service: Arc<MallService>,
    pub audit: SharedAudit,
    pub tenant_scoped: bool,
    pub refund_gateway: Option<Arc<dyn RefundGateway>>,
    pub notifier: Option<Arc<dyn MallNotifier>>,
    pub distribution: Option<Arc<dyn forge_module_distribution_api::MemberDistributionService>>,
}

async fn distribute_paid(state: &MallHttpState, order: &OrderView) {
    let Some(distribution) = state.distribution.as_ref() else {
        return;
    };
    let Some(tenant) = order.order.tenant_id.as_deref() else {
        return;
    };
    if let Err(error) = distribution
        .on_paid(
            tenant,
            &order.order.buyer_id,
            "mall",
            &order.order.id,
            order.order.paid_cents,
        )
        .await
    {
        tracing::warn!(order = %order.order.id, error = %error, "distribution accrual failed");
    }
}

async fn distribute_refund(state: &MallHttpState, order_id: &str, amount_cents: i64) {
    let Some(distribution) = state.distribution.as_ref() else {
        return;
    };
    let Ok(Some(order)) = state.service.store().get_order(order_id).await else {
        return;
    };
    let Some(tenant) = order.order.tenant_id.as_deref() else {
        return;
    };
    if let Err(error) = distribution
        .on_refund(tenant, "mall", order_id, amount_cents)
        .await
    {
        tracing::warn!(order = %order_id, error = %error, "distribution refund reversal failed");
    }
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

fn mall_visible(access: &MallAccess, tenant: Option<&str>) -> bool {
    match access {
        MallAccess::Off | MallAccess::All => true,
        MallAccess::Tenant(t) => tenant == Some(t.as_str()) || tenant.is_none(),
    }
}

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

fn mall_writable(access: &MallAccess, tenant: Option<&str>) -> bool {
    !matches!(access, MallAccess::Tenant(_)) || tenant.is_some()
}

fn ensure_writable(access: &MallAccess, tenant: Option<&str>) -> Result<(), WebError> {
    if mall_writable(access, tenant) {
        Ok(())
    } else {
        Err(WebError::Forbidden(
            "global records are managed by platform operators".into(),
        ))
    }
}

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

async fn list_merchants(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<Merchant> = state
        .service
        .list_merchants_for_mode()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|m| mall_visible(&access, m.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({
        "data": rows,
        "total": (rows_len(&rows)),
        "mode": state.service.mode(),
        "default_merchant": state.service.default_merchant(),
    })))
}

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

async fn upsert_merchant(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<MerchantBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.merchant.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.unwrap_or_default();
    let mut existing_tenant: Option<String> = None;
    if !id.is_empty() {
        if let Some(existing) = state.service.store().get_merchant(&id).await.map_err(map)? {
            if !mall_visible(&access, existing.tenant_id.as_deref()) {
                return Err(WebError::NotFound);
            }
            ensure_writable(&access, existing.tenant_id.as_deref())?;
            existing_tenant = existing.tenant_id;
        }
    }
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let merchant = Merchant {
        id,
        name: body.name,
        status: body.status,
        contact_name: body.contact_name,
        contact_phone: body.contact_phone,
        commission_bps: body.commission_bps,
        currency: body.currency,
        tenant_id,
        created_at_unix_ms: 0,
        updated_at_unix_ms: 0,
    };
    let saved = state.service.upsert_merchant(merchant).await.map_err(map)?;
    audit(
        &state.audit,
        &user,
        "merchant.write",
        &saved.id,
        json!({ "after": saved }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}

async fn list_categories(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<Category> = state
        .service
        .store()
        .list_categories()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|c| mall_visible(&access, c.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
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

async fn upsert_category(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<CategoryBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.product.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.unwrap_or_default();
    let categories = state.service.store().list_categories().await.map_err(map)?;
    let mut existing_tenant: Option<String> = None;
    if !id.is_empty() {
        if let Some(existing) = categories.iter().find(|c| c.id == id) {
            if !mall_visible(&access, existing.tenant_id.as_deref()) {
                return Err(WebError::NotFound);
            }
            ensure_writable(&access, existing.tenant_id.as_deref())?;
            existing_tenant = existing.tenant_id.clone();
        }
    }
    let parent_id = body.parent_id.filter(|value| !value.is_empty());
    if let Some(parent) = parent_id.as_deref() {
        if parent == id {
            return Err(WebError::BadRequest(
                "category cannot be its own parent".into(),
            ));
        }
        let visible = categories
            .iter()
            .find(|row| row.id == parent && mall_visible(&access, row.tenant_id.as_deref()));
        if visible.is_none() {
            return Err(WebError::BadRequest("unknown parent category".into()));
        }
        let mut cursor = Some(parent.to_string());
        let mut depth = 0;
        while let Some(current) = cursor {
            if current == id {
                return Err(WebError::BadRequest("category cycle".into()));
            }
            depth += 1;
            if depth > categories.len() {
                return Err(WebError::BadRequest("category cycle".into()));
            }
            cursor = categories
                .iter()
                .find(|row| row.id == current)
                .and_then(|row| row.parent_id.clone());
        }
    }
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let category = Category {
        id,
        parent_id,
        name: body.name,
        sort: body.sort,
        status: body.status,
        tenant_id,
        created_at_unix_ms: 0,
        updated_at_unix_ms: 0,
    };
    let saved = state
        .service
        .store()
        .upsert_category(category)
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "category.write",
        &saved.id,
        json!({ "name": saved.name, "status": saved.status }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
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

async fn list_member_levels(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<MemberLevel> = state
        .service
        .store()
        .list_member_levels()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

async fn upsert_member_level(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<LevelBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.member.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .store()
            .list_member_levels()
            .await
            .map_err(map)?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(WebError::NotFound)?;
        if !mall_visible(&access, existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }
        ensure_writable(&access, existing.tenant_id.as_deref())?;
        existing_tenant = existing.tenant_id;
    }
    let mut tenant_id = write_tenant(&user, state.tenant_scoped)?;
    if tenant_id.is_none() && state.tenant_scoped {
        tenant_id = existing_tenant;
    }
    let saved = state
        .service
        .store()
        .upsert_member_level(MemberLevel {
            id,
            name: body.name,
            min_growth: body.min_growth,
            discount_bps: body.discount_bps,
            status: body.status,
            tenant_id,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "level.write",
        &saved.id,
        json!({ "name": saved.name }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}

async fn list_member_accounts(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows = state
        .service
        .store()
        .list_member_accounts(tenant_filter(&access).as_deref())
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

async fn member_account_ledger(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(member_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let account = state
        .service
        .store()
        .member_account(
            tenant_filter(&access)
                .as_deref()
                .ok_or_else(|| WebError::BadRequest("tenant required".into()))?,
            &member_id,
        )
        .await
        .map_err(map)?;
    let tenant = account.account.tenant_id.clone();
    let ledger = state
        .service
        .store()
        .member_ledger(&tenant, &member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "account": account, "ledger": ledger })))
}

async fn list_brands(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<Brand> = state
        .service
        .store()
        .list_brands()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

async fn upsert_brand(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<BrandBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.product.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .store()
            .list_brands()
            .await
            .map_err(map)?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(WebError::NotFound)?;
        if !mall_visible(&access, existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }
        ensure_writable(&access, existing.tenant_id.as_deref())?;
        existing_tenant = existing.tenant_id;
    }
    let mut tenant_id = write_tenant(&user, state.tenant_scoped)?;
    if tenant_id.is_none() && state.tenant_scoped {
        tenant_id = existing_tenant;
    }
    let saved = state
        .service
        .store()
        .upsert_brand(Brand {
            id,
            name: body.name,
            logo_url: body.logo_url,
            sort: body.sort,
            status: body.status,
            tenant_id,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "brand.write",
        &saved.id,
        json!({ "name": saved.name }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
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

async fn list_freight_templates(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<FreightTemplate> = state
        .service
        .store()
        .list_freight_templates()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

async fn upsert_freight_template(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<FreightBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.product.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .store()
            .list_freight_templates()
            .await
            .map_err(map)?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(WebError::NotFound)?;
        if !mall_visible(&access, existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }
        ensure_writable(&access, existing.tenant_id.as_deref())?;
        existing_tenant = existing.tenant_id;
    }
    let mut tenant_id = write_tenant(&user, state.tenant_scoped)?;
    if tenant_id.is_none() && state.tenant_scoped {
        tenant_id = existing_tenant;
    }
    let saved = state
        .service
        .store()
        .upsert_freight_template(FreightTemplate {
            id,
            name: body.name,
            base_cents: body.base_cents,
            free_over_cents: body.free_over_cents,
            status: body.status,
            tenant_id,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "freight.write",
        &saved.id,
        json!({ "name": saved.name }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}

async fn list_products(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let (page, size) = page_from_query(&params);
    let filter = ProductFilter {
        merchant_id: params.get("merchant_id").cloned(),
        category_id: params.get("category_id").cloned(),
        status: params.get("status").cloned(),
        query: params.get("q").cloned(),
        tenant_id: tenant_filter(&access),
        include_global: state.tenant_scoped,
        on_sale_only: false,
        limit: Some(size as i64),
        offset: Some(((page - 1) * size) as i64),
    };
    let total = state
        .service
        .store()
        .count_products(&filter)
        .await
        .map_err(map)?;
    let rows = state
        .service
        .store()
        .list_products(filter)
        .await
        .map_err(map)?;
    Ok(Json(page_json_page(rows, total, page, size)))
}

async fn get_product(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .store()
        .get_product(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.product.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    Ok(Json(json!({ "data": view })))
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

async fn upsert_product(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<ProductBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.product.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.unwrap_or_default();
    let mut merchant_id = body.merchant_id.unwrap_or_default();
    let mut existing_tenant: Option<String> = None;
    if !id.is_empty() {
        if let Some(existing) = state.service.store().get_product(&id).await.map_err(map)? {
            if !mall_visible(&access, existing.product.tenant_id.as_deref()) {
                return Err(WebError::NotFound);
            }
            ensure_writable(&access, existing.product.tenant_id.as_deref())?;
            existing_tenant = existing.product.tenant_id;
            if merchant_id.is_empty() {
                merchant_id = existing.product.merchant_id;
            }
        }
    }
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let merchant = state
        .service
        .store()
        .get_merchant(&merchant_id)
        .await
        .map_err(map)?
        .ok_or_else(|| WebError::BadRequest("unknown merchant".into()))?;
    if !mall_visible(&access, merchant.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let category_id = body.category_id.filter(|value| !value.is_empty());
    if let Some(category) = category_id.as_deref() {
        let exists = state
            .service
            .store()
            .list_categories()
            .await
            .map_err(map)?
            .into_iter()
            .any(|row| row.id == category && mall_visible(&access, row.tenant_id.as_deref()));
        if !exists {
            return Err(WebError::BadRequest("unknown category".into()));
        }
    }
    let brand_id = body.brand_id.filter(|value| !value.is_empty());
    if let Some(brand) = brand_id.as_deref() {
        let exists = state
            .service
            .store()
            .list_brands()
            .await
            .map_err(map)?
            .into_iter()
            .any(|row| row.id == brand && mall_visible(&access, row.tenant_id.as_deref()));
        if !exists {
            return Err(WebError::BadRequest("unknown brand".into()));
        }
    }
    let freight_template_id = body.freight_template_id.filter(|value| !value.is_empty());
    if let Some(template) = freight_template_id.as_deref() {
        let exists = state
            .service
            .store()
            .list_freight_templates()
            .await
            .map_err(map)?
            .into_iter()
            .any(|row| row.id == template && mall_visible(&access, row.tenant_id.as_deref()));
        if !exists {
            return Err(WebError::BadRequest("unknown freight template".into()));
        }
    }
    let product = Product {
        id,
        merchant_id,
        category_id,
        brand_id,
        freight_template_id,
        title: body.title,
        subtitle: body.subtitle,
        description: body.description,
        images: body.images,
        status: body.status,
        sort: body.sort,
        sales: 0,
        tax_bps: body.tax_bps,
        tenant_id,
        deleted: false,
        version: 0,
        created_at_unix_ms: 0,
        updated_at_unix_ms: 0,
    };
    let skus = body
        .skus
        .into_iter()
        .map(|sku| Sku {
            id: sku.id.unwrap_or_default(),
            product_id: String::new(),
            merchant_id: String::new(),
            code: sku.code,
            spec: sku.spec,
            price_cents: sku.price_cents,
            compare_at_cents: sku.compare_at_cents,
            cost_cents: sku.cost_cents,
            stock: sku.stock,
            reserved: 0,
            status: sku.status,
            version: 0,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        })
        .collect();
    let saved = state
        .service
        .upsert_product(product, skus, &user.user.id)
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "product.write",
        &saved.product.id,
        json!({ "title": saved.product.title, "status": saved.product.status }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}

#[derive(Debug, Deserialize)]
struct StatusBody {
    status: String,
}

async fn set_product_status(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<StatusBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.product.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .store()
        .get_product(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.product.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    ensure_writable(&access, view.product.tenant_id.as_deref())?;
    if !matches!(
        body.status.as_str(),
        "draft" | "on_sale" | "off_sale" | "archived"
    ) {
        return Err(WebError::BadRequest("invalid product status".into()));
    }
    let mut product = view.product;
    product.status = body.status;
    let saved = state
        .service
        .upsert_product(product, view.skus, &user.user.id)
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "product.status",
        &saved.product.id,
        json!({ "status": saved.product.status }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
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

async fn adjust_stock(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(sku_id): Path<String>,
    Json(body): Json<StockBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.inventory.adjust")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let products = state
        .service
        .store()
        .list_products(ProductFilter {
            tenant_id: tenant_filter(&access),
            include_global: true,
            ..ProductFilter::default()
        })
        .await
        .map_err(map)?;
    let visible = products.iter().any(|p| {
        p.skus.iter().any(|s| s.id == sku_id)
            && mall_visible(&access, p.product.tenant_id.as_deref())
    });
    if !visible {
        return Err(WebError::NotFound);
    }
    let sku = state
        .service
        .store()
        .adjust_stock(&sku_id, body.delta, &body.reason, &user.user.id)
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "inventory.adjust",
        &sku_id,
        json!({ "delta": body.delta, "reason": body.reason }),
    )
    .await?;
    Ok(Json(json!({ "data": sku })))
}

async fn expire_orders(state: &MallHttpState) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0);
    if let Err(error) = state
        .service
        .store()
        .expire_pending_orders(now.saturating_sub(ORDER_PAYMENT_TTL_MS))
        .await
    {
        tracing::warn!(error = %error, "mall order expiry failed");
    }
}

async fn list_orders(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    expire_orders(&state).await;
    let (page, size) = page_from_query(&params);
    let filter = OrderFilter {
        merchant_id: params.get("merchant_id").cloned(),
        buyer_id: params.get("buyer_id").cloned(),
        status: params.get("status").cloned(),
        checkout_no: params.get("checkout_no").cloned(),
        tenant_id: tenant_filter(&access),
        limit: Some(size as i64),
        offset: Some(((page - 1) * size) as i64),
    };
    let total = state
        .service
        .store()
        .count_orders(&filter)
        .await
        .map_err(map)?;
    let rows = state
        .service
        .store()
        .list_orders(filter)
        .await
        .map_err(map)?;
    Ok(Json(page_json_page(rows, total, page, size)))
}

async fn get_order(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .store()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    Ok(Json(json!({ "data": view })))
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

async fn pay_order(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<PayBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.order.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .store()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let order = state
        .service
        .store()
        .mark_paid(PaidOrder {
            order_id: id.clone(),
            provider: body.provider,
            channel: body.channel,
            external_no: body.external_no,
            gateway_attempt_id: None,
            amount_cents: body.amount_cents.unwrap_or(view.order.payable_cents),
            actor: Some(user.user.id.clone()),
        })
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "order.pay",
        &id,
        json!({ "amount": order.order.paid_cents }),
    )
    .await?;
    distribute_paid(&state, &order).await;
    notify_order(&state, &order, "Order paid", &order.order.order_no).await;
    Ok(Json(json!({ "data": order })))
}

#[derive(Debug, Deserialize)]
struct ShipBody {
    carrier: String,
    tracking_no: String,
}

async fn ship_order(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<ShipBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.order.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .store()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let order = state
        .service
        .store()
        .ship_order(ShipOrder {
            order_id: id.clone(),
            carrier: body.carrier,
            tracking_no: body.tracking_no,
            actor: Some(user.user.id.clone()),
        })
        .await
        .map_err(map)?;
    audit(&state.audit, &user, "order.ship", &id, json!({})).await?;
    notify_order(&state, &order, "Order shipped", &order.order.order_no).await;
    Ok(Json(json!({ "data": order })))
}

async fn deliver_order(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.order.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .store()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let order = state
        .service
        .store()
        .deliver_order(&id, &user.user.id)
        .await
        .map_err(map)?;
    audit(&state.audit, &user, "order.deliver", &id, json!({})).await?;
    notify_order(&state, &order, "Order delivered", &order.order.order_no).await;
    Ok(Json(json!({ "data": order })))
}

#[derive(Debug, Deserialize, Default)]
struct CancelBody {
    #[serde(default)]
    note: Option<String>,
}

async fn cancel_order(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<CancelBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.order.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .store()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let order = state
        .service
        .store()
        .cancel_order(&id, &user.user.id, body.note.as_deref())
        .await
        .map_err(map)?;
    audit(&state.audit, &user, "order.cancel", &id, json!({})).await?;
    notify_order(&state, &order, "Order cancelled", &order.order.order_no).await;
    Ok(Json(json!({ "data": order })))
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

async fn list_shipment_events(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let order = state
        .service
        .store()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, order.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let events = state
        .service
        .store()
        .list_shipment_events(&id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": events })))
}

async fn append_shipment_event(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<ShipmentEventBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.order.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let order = state
        .service
        .store()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, order.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let event = state
        .service
        .store()
        .append_shipment_event(
            &id,
            body.shipment_id.as_deref(),
            &body.status,
            body.description.as_deref(),
            body.occurred_at_unix_ms.unwrap_or_else(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_millis() as u64)
                    .unwrap_or(0)
            }),
        )
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "shipment.event",
        &id,
        json!({ "status": event.status }),
    )
    .await?;
    Ok(Json(json!({ "data": event })))
}

async fn list_refunds(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let status = params.get("status").cloned();
    let rows = state
        .service
        .store()
        .list_refunds(status.as_deref())
        .await
        .map_err(map)?;
    let mut visible = Vec::new();
    for refund in rows {
        if let Some(order) = state
            .service
            .store()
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

async fn create_refund(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<RefundBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.refund.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let order = state
        .service
        .store()
        .get_order(&body.order_id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, order.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let refund = state
        .service
        .store()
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

#[derive(Debug, Deserialize)]
struct DecisionBody {
    approve: bool,
    #[serde(default)]
    note: Option<String>,
}

async fn decide_refund(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<DecisionBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.refund.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let refunds = state
        .service
        .store()
        .list_refunds(None)
        .await
        .map_err(map)?;
    let refund = refunds
        .into_iter()
        .find(|r| r.id == id)
        .ok_or(WebError::NotFound)?;
    let order = state
        .service
        .store()
        .get_order(&refund.order_id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, order.order.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    if body.approve {
        if let Some(payment) = order.payments.iter().rev().find(|payment| {
            payment
                .gateway_attempt_id
                .as_deref()
                .is_some_and(|id| !id.trim().is_empty())
        }) {
            let gateway = state.refund_gateway.as_ref().ok_or_else(|| {
                WebError::Unavailable("payment gateway refund is not configured".into())
            })?;
            let tenant = order.order.tenant_id.as_deref().ok_or_else(|| {
                WebError::BadRequest("tenant is required for gateway refund".into())
            })?;
            gateway
                .refund(
                    tenant,
                    payment.gateway_attempt_id.as_deref().unwrap_or_default(),
                    refund.amount_cents,
                    &refund.id,
                    Some(&refund.reason),
                )
                .await
                .map_err(WebError::BadGateway)?;
        }
    }
    let refund = state
        .service
        .store()
        .decide_refund(RefundDecision {
            refund_id: id.clone(),
            approve: body.approve,
            operator: user.user.id.clone(),
            note: body.note,
        })
        .await
        .map_err(map)?;
    if body.approve {
        distribute_refund(&state, &refund.order_id, refund.amount_cents).await;
    }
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

async fn list_coupons(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows = state
        .service
        .store()
        .list_coupons(tenant_filter(&access).as_deref(), state.tenant_scoped)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

async fn upsert_coupon(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<CouponBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.promotion.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.unwrap_or_default();
    let mut existing_tenant: Option<String> = None;
    if !id.is_empty() {
        let existing = state
            .service
            .store()
            .list_coupons(tenant_filter(&access).as_deref(), state.tenant_scoped)
            .await
            .map_err(map)?
            .into_iter()
            .find(|coupon| coupon.id == id)
            .ok_or(WebError::NotFound)?;
        ensure_writable(&access, existing.tenant_id.as_deref())?;
        existing_tenant = existing.tenant_id;
    }
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let coupon = state
        .service
        .store()
        .upsert_coupon(Coupon {
            id,
            code: body.code,
            name: body.name,
            kind: body.kind,
            value: body.value,
            min_spend_cents: body.min_spend_cents,
            max_discount_cents: body.max_discount_cents,
            starts_at_unix_ms: body.starts_at_unix_ms,
            ends_at_unix_ms: body.ends_at_unix_ms,
            total_quota: body.total_quota,
            per_member_limit: body.per_member_limit,
            used_count: 0,
            status: body.status,
            currency: body.currency,
            tenant_id,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "coupon.write",
        &coupon.id,
        json!({ "code": coupon.code, "status": coupon.status }),
    )
    .await?;
    Ok(Json(json!({ "data": coupon })))
}

async fn sales_report(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0);
    let from = params
        .get("from")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or_else(|| now.saturating_sub(30 * 86_400_000));
    let to = params
        .get("to")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(now);
    let rows = state
        .service
        .store()
        .sales_report(tenant_filter(&access).as_deref(), from, to)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "from": from, "to": to })))
}

async fn list_returns(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows = state
        .service
        .store()
        .list_returns(
            tenant_filter(&access).as_deref(),
            None,
            params.get("status").map(String::as_str),
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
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

async fn decide_return(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<DecideReturnBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.refund.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let ret = state
        .service
        .store()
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
            .store()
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
            .store()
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
        let refund = state
            .service
            .store()
            .decide_refund(RefundDecision {
                refund_id: refund.id.clone(),
                approve: true,
                operator: user.user.id.clone(),
                note: body.note.clone(),
            })
            .await
            .map_err(map)?;
        distribute_refund(&state, &refund.order_id, refund.amount_cents).await;
        refund_id = Some(refund.id);
    }
    let ret = state
        .service
        .store()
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

async fn list_reviews(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let (page, size) = page_from_query(&params);
    let rows = state
        .service
        .store()
        .list_reviews(
            tenant_filter(&access).as_deref(),
            params.get("product_id").map(String::as_str),
            params.get("status").map(String::as_str),
            size as i64,
            (page - 1) as i64 * size as i64,
        )
        .await
        .map_err(map)?;
    Ok(Json(page_json_page(rows, 0, page, size)))
}

#[derive(Debug, Deserialize)]
struct ModerateReviewBody {
    status: String,
    #[serde(default)]
    reply: Option<String>,
}

async fn moderate_review(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<ModerateReviewBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.review.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let exists = state
        .service
        .store()
        .list_reviews(tenant_filter(&access).as_deref(), None, None, i64::MAX, 0)
        .await
        .map_err(map)?
        .into_iter()
        .any(|review| review.id == id);
    if !exists {
        return Err(WebError::NotFound);
    }
    let review = state
        .service
        .store()
        .moderate_review(&id, &body.status, body.reply.as_deref())
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "review.moderate",
        &id,
        json!({ "status": review.status }),
    )
    .await?;
    Ok(Json(json!({ "data": review })))
}

async fn list_invoices(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows = state
        .service
        .store()
        .list_invoices(
            tenant_filter(&access).as_deref(),
            None,
            params.get("status").map(String::as_str),
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

#[derive(Debug, Deserialize)]
struct DecideInvoiceBody {
    status: String,
    #[serde(default)]
    invoice_url: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

async fn decide_invoice(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<DecideInvoiceBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.invoice.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let exists = state
        .service
        .store()
        .list_invoices(tenant_filter(&access).as_deref(), None, None)
        .await
        .map_err(map)?
        .into_iter()
        .any(|invoice| invoice.id == id);
    if !exists {
        return Err(WebError::NotFound);
    }
    let invoice = state
        .service
        .store()
        .decide_invoice(
            &id,
            &body.status,
            body.invoice_url.as_deref(),
            body.note.as_deref(),
        )
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "invoice.decide",
        &id,
        json!({ "status": invoice.status }),
    )
    .await?;
    Ok(Json(json!({ "data": invoice })))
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

async fn list_full_reductions(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<FullReduction> = state
        .service
        .store()
        .list_full_reductions()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

async fn upsert_full_reduction(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<FullReductionBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.promotion.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .store()
            .list_full_reductions()
            .await
            .map_err(map)?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(WebError::NotFound)?;
        if !mall_visible(&access, existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }
        ensure_writable(&access, existing.tenant_id.as_deref())?;
        existing_tenant = existing.tenant_id;
    }
    let mut tenant_id = write_tenant(&user, state.tenant_scoped)?;
    if tenant_id.is_none() && state.tenant_scoped {
        tenant_id = existing_tenant;
    }
    let saved = state
        .service
        .store()
        .upsert_full_reduction(FullReduction {
            id,
            name: body.name,
            threshold_cents: body.threshold_cents,
            discount_cents: body.discount_cents,
            currency: body.currency,
            starts_at_unix_ms: body.starts_at_unix_ms,
            ends_at_unix_ms: body.ends_at_unix_ms,
            status: body.status,
            tenant_id,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "full_reduction.write",
        &saved.id,
        json!({ "name": saved.name }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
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

async fn list_flash_sales(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<FlashSale> = state
        .service
        .store()
        .list_flash_sales()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

async fn upsert_flash_sale(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<FlashBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.promotion.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .store()
            .list_flash_sales()
            .await
            .map_err(map)?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(WebError::NotFound)?;
        if !mall_visible(&access, existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }
        ensure_writable(&access, existing.tenant_id.as_deref())?;
        existing_tenant = existing.tenant_id;
    }
    let mut tenant_id = write_tenant(&user, state.tenant_scoped)?;
    if tenant_id.is_none() && state.tenant_scoped {
        tenant_id = existing_tenant;
    }
    let sale = state
        .service
        .store()
        .upsert_flash_sale(
            FlashSale {
                id,
                name: body.name,
                starts_at_unix_ms: body.starts_at_unix_ms,
                ends_at_unix_ms: body.ends_at_unix_ms,
                status: body.status,
                tenant_id,
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
                items: Vec::new(),
            },
            body.items
                .into_iter()
                .map(|item| FlashSaleItem {
                    id: item.id.unwrap_or_default(),
                    sale_id: String::new(),
                    sku_id: item.sku_id,
                    price_cents: item.price_cents,
                    quota: item.quota,
                    sold: 0,
                    limit_per_member: item.limit_per_member,
                })
                .collect(),
        )
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "flash_sale.write",
        &sale.id,
        json!({ "name": sale.name }),
    )
    .await?;
    Ok(Json(json!({ "data": sale })))
}

async fn merchant_balance(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(merchant_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let merchant = state
        .service
        .store()
        .get_merchant(&merchant_id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, merchant.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let tenant = tenant_filter(&access);
    let balance = state
        .service
        .store()
        .merchant_balance(&merchant_id, tenant.as_deref())
        .await
        .map_err(map)?;
    let ledger = state
        .service
        .store()
        .merchant_ledger(&merchant_id, tenant.as_deref())
        .await
        .map_err(map)?;
    Ok(Json(json!({ "balance_cents": balance, "ledger": ledger })))
}

#[derive(Debug, Deserialize)]
struct SettleBody {
    merchant_id: String,
    period_start: String,
    period_end: String,
}

async fn settle_merchant(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<SettleBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.settlement.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let merchant = state
        .service
        .store()
        .get_merchant(&body.merchant_id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, merchant.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let settlement = state
        .service
        .store()
        .settle_merchant(
            &body.merchant_id,
            &body.period_start,
            &body.period_end,
            &user.user.id,
            tenant_filter(&access).as_deref(),
        )
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "settlement.create",
        &settlement.id,
        json!({ "merchant": body.merchant_id }),
    )
    .await?;
    Ok(Json(json!({ "data": settlement })))
}

async fn list_settlements(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows = state
        .service
        .store()
        .list_settlements(
            params.get("merchant_id").map(String::as_str),
            tenant_filter(&access).as_deref(),
        )
        .await
        .map_err(map)?;
    let mut visible = Vec::new();
    for row in rows {
        if let Some(merchant) = state
            .service
            .store()
            .get_merchant(&row.merchant_id)
            .await
            .map_err(map)?
        {
            if mall_visible(&access, merchant.tenant_id.as_deref()) {
                visible.push(row);
            }
        }
    }
    Ok(Json(
        json!({ "data": visible, "total": (rows_len(&visible)) }),
    ))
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
        .with_state(state);
    RouterContribution::new(router, catalog)
}

// ---------------- Member / storefront ----------------

async fn member_categories(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows: Vec<Category> = state
        .service
        .store()
        .list_categories()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|c| c.status == "active")
        .filter(|c| {
            c.tenant_id.is_none() || c.tenant_id.as_deref() == Some(principal.tenant_id.as_str())
        })
        .collect();
    Ok(Json(json!({ "data": rows })))
}

async fn member_products(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    let (page, size) = page_from_query(&params);
    let filter = ProductFilter {
        merchant_id: params.get("merchant_id").cloned(),
        category_id: params.get("category_id").cloned(),
        status: None,
        query: params.get("q").cloned(),
        tenant_id: Some(principal.tenant_id.clone()),
        include_global: true,
        on_sale_only: true,
        limit: Some(size as i64),
        offset: Some(((page - 1) * size) as i64),
    };
    let total = state
        .service
        .store()
        .count_products(&filter)
        .await
        .map_err(map)?;
    let rows = state
        .service
        .store()
        .list_products(filter)
        .await
        .map_err(map)?;
    Ok(Json(page_json_page(rows, total, page, size)))
}

async fn member_product(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let mut view = state
        .service
        .store()
        .get_product(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if view.product.status != "on_sale"
        || !mall_visible(
            &MallAccess::Tenant(principal.tenant_id.clone()),
            view.product.tenant_id.as_deref(),
        )
    {
        return Err(WebError::NotFound);
    }
    let merchant = state
        .service
        .store()
        .get_merchant(&view.product.merchant_id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if merchant.status != "active" {
        return Err(WebError::NotFound);
    }
    view.skus.retain(|sku| sku.status == "active");
    Ok(Json(json!({ "data": view })))
}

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

async fn member_checkout(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<CheckoutBody>,
) -> Result<Json<Value>, WebError> {
    let orders = state
        .service
        .place_order(CheckoutRequest {
            checkout_no: body.checkout_no,
            buyer_id: principal.member_id.clone(),
            items: body.items,
            address: body.address,
            remark: body.remark,
            tenant_id: Some(principal.tenant_id.clone()),
            coupon_claim_id: body.coupon_claim_id,
            points_to_use: body.points_to_use,
            promotion: None,
        })
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": orders })))
}

async fn member_shipment_events(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let order = state
        .service
        .store()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if order.order.buyer_id != principal.member_id
        || order.order.tenant_id.as_deref() != Some(principal.tenant_id.as_str())
    {
        return Err(WebError::NotFound);
    }
    let events = state
        .service
        .store()
        .list_shipment_events(&id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": events })))
}

async fn member_orders(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    expire_orders(&state).await;
    let (page, size) = page_from_query(&params);
    let filter = OrderFilter {
        buyer_id: Some(principal.member_id.clone()),
        tenant_id: Some(principal.tenant_id.clone()),
        limit: Some(size as i64),
        offset: Some(((page - 1) * size) as i64),
        ..OrderFilter::default()
    };
    let total = state
        .service
        .store()
        .count_orders(&filter)
        .await
        .map_err(map)?;
    let rows = state
        .service
        .store()
        .list_orders(filter)
        .await
        .map_err(map)?;
    Ok(Json(page_json_page(rows, total, page, size)))
}

async fn member_order(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let view = state
        .service
        .store()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if view.order.buyer_id != principal.member_id
        || view.order.tenant_id.as_deref() != Some(principal.tenant_id.as_str())
    {
        return Err(WebError::NotFound);
    }
    Ok(Json(json!({ "data": view })))
}

async fn member_cancel(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let view = state
        .service
        .store()
        .get_order(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if view.order.buyer_id != principal.member_id
        || view.order.tenant_id.as_deref() != Some(principal.tenant_id.as_str())
    {
        return Err(WebError::NotFound);
    }
    let order = state
        .service
        .store()
        .cancel_order(&id, &principal.member_id, Some("member cancel"))
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": order })))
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

async fn member_refund(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<MemberRefundBody>,
) -> Result<Json<Value>, WebError> {
    let order = state
        .service
        .store()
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
        .store()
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

async fn member_cart(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let items = state
        .service
        .store()
        .list_cart(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": items })))
}

#[derive(Debug, Deserialize)]
struct CartItemBody {
    sku_id: String,
    quantity: i32,
}

async fn member_cart_add(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<CartItemBody>,
) -> Result<Json<Value>, WebError> {
    let item = state
        .service
        .store()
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

#[derive(Debug, Deserialize)]
struct CartSelectBody {
    selected: bool,
}

async fn member_cart_select(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(sku_id): Path<String>,
    Json(body): Json<CartSelectBody>,
) -> Result<Json<Value>, WebError> {
    state
        .service
        .store()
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

async fn member_cart_remove(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(sku_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    state
        .service
        .store()
        .remove_cart_item(&principal.tenant_id, &principal.member_id, &sku_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "ok": true })))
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

async fn member_checkout_cart(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<CartCheckoutBody>,
) -> Result<Json<Value>, WebError> {
    let items = state
        .service
        .store()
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
        .store()
        .clear_selected_cart(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": orders })))
}

#[derive(Debug, Deserialize)]
struct ReturnBody {
    order_item_id: String,
    quantity: i32,
    reason: String,
}

async fn member_request_return(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<ReturnBody>,
) -> Result<Json<Value>, WebError> {
    let ret = state
        .service
        .store()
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

async fn member_returns(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows = state
        .service
        .store()
        .list_returns(
            Some(principal.tenant_id.as_str()),
            Some(principal.member_id.as_str()),
            None,
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows })))
}

async fn member_coupons(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows = state
        .service
        .store()
        .list_member_coupons(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows })))
}

#[derive(Debug, Deserialize)]
struct ClaimCouponBody {
    code: String,
}

async fn member_claim_coupon(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<ClaimCouponBody>,
) -> Result<Json<Value>, WebError> {
    let claim = state
        .service
        .store()
        .claim_coupon(&principal.tenant_id, &principal.member_id, &body.code)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": claim })))
}

#[derive(Debug, Deserialize)]
struct ReviewBody {
    order_item_id: String,
    rating: i32,
    content: String,
    #[serde(default)]
    images: Vec<String>,
}

async fn member_create_review(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<ReviewBody>,
) -> Result<Json<Value>, WebError> {
    let review = state
        .service
        .store()
        .create_review(
            &principal.tenant_id,
            &principal.member_id,
            &body.order_item_id,
            body.rating,
            &body.content,
            body.images,
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": review })))
}

async fn member_product_reviews(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    let (page, size) = page_from_query(&params);
    let rows = state
        .service
        .store()
        .list_reviews(
            Some(principal.tenant_id.as_str()),
            Some(&id),
            Some("approved"),
            size as i64,
            (page - 1) as i64 * size as i64,
        )
        .await
        .map_err(map)?;
    Ok(Json(page_json_page(rows, 0, page, size)))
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

async fn member_request_invoice(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<InvoiceBody>,
) -> Result<Json<Value>, WebError> {
    let invoice = state
        .service
        .store()
        .request_invoice(
            &principal.tenant_id,
            &principal.member_id,
            &body.order_id,
            &body.kind,
            &body.title,
            body.tax_no.as_deref(),
            body.email.as_deref(),
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": invoice })))
}

async fn member_invoices(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows = state
        .service
        .store()
        .list_invoices(
            Some(principal.tenant_id.as_str()),
            Some(principal.member_id.as_str()),
            None,
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows })))
}

async fn member_account(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let account = state
        .service
        .store()
        .member_account(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": account })))
}

async fn member_signin(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let result = state
        .service
        .store()
        .sign_in(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": result })))
}

async fn member_account_ledger_self(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let ledger = state
        .service
        .store()
        .member_ledger(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": ledger })))
}

async fn member_flash_sales(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0);
    let rows: Vec<FlashSale> = state
        .service
        .store()
        .list_flash_sales()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|sale| {
            sale.status == "active"
                && (sale.starts_at_unix_ms == 0 || now >= sale.starts_at_unix_ms)
                && (sale.ends_at_unix_ms == 0 || now <= sale.ends_at_unix_ms)
                && (sale.tenant_id.as_deref() == Some(principal.tenant_id.as_str())
                    || sale.tenant_id.is_none())
        })
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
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

async fn list_group_activities(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<GroupActivity> = state
        .service
        .store()
        .list_group_activities()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn upsert_group_activity(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<GroupActivityBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.promotion.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .store()
            .list_group_activities()
            .await
            .map_err(map)?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(WebError::NotFound)?;
        if !mall_visible(&access, existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }
        ensure_writable(&access, existing.tenant_id.as_deref())?;
        existing_tenant = existing.tenant_id;
    }
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let activity = state
        .service
        .store()
        .upsert_group_activity(GroupActivity {
            id,
            name: body.name,
            sku_id: body.sku_id,
            group_price_cents: body.group_price_cents,
            required_members: body.required_members,
            limit_per_member: body.limit_per_member,
            duration_hours: body.duration_hours,
            starts_at_unix_ms: body.starts_at_unix_ms,
            ends_at_unix_ms: body.ends_at_unix_ms,
            status: body.status,
            tenant_id,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "group_activity.upsert",
        &activity.id,
        json!({ "name": activity.name, "sku_id": activity.sku_id }),
    )
    .await?;
    Ok(Json(json!({ "data": activity })))
}

async fn list_group_records(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<GroupRecordView> = state
        .service
        .store()
        .list_group_records(None, None)
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.activity.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn list_bargain_activities(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<BargainActivity> = state
        .service
        .store()
        .list_bargain_activities()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn upsert_bargain_activity(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<BargainActivityBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.promotion.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .store()
            .list_bargain_activities()
            .await
            .map_err(map)?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(WebError::NotFound)?;
        if !mall_visible(&access, existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }
        ensure_writable(&access, existing.tenant_id.as_deref())?;
        existing_tenant = existing.tenant_id;
    }
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let activity = state
        .service
        .store()
        .upsert_bargain_activity(BargainActivity {
            id,
            name: body.name,
            sku_id: body.sku_id,
            first_price_cents: body.first_price_cents,
            floor_price_cents: body.floor_price_cents,
            min_reduce_cents: body.min_reduce_cents,
            max_reduce_cents: body.max_reduce_cents,
            help_max_count: body.help_max_count,
            duration_hours: body.duration_hours,
            starts_at_unix_ms: body.starts_at_unix_ms,
            ends_at_unix_ms: body.ends_at_unix_ms,
            status: body.status,
            tenant_id,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "bargain_activity.upsert",
        &activity.id,
        json!({ "name": activity.name, "sku_id": activity.sku_id }),
    )
    .await?;
    Ok(Json(json!({ "data": activity })))
}

async fn list_bargain_records(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<BargainRecordView> = state
        .service
        .store()
        .list_bargain_records(None, None)
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.activity.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn list_points_activities(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<PointsActivity> = state
        .service
        .store()
        .list_points_activities()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn upsert_points_activity(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<PointsActivityBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.promotion.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .store()
            .list_points_activities()
            .await
            .map_err(map)?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(WebError::NotFound)?;
        if !mall_visible(&access, existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }
        ensure_writable(&access, existing.tenant_id.as_deref())?;
        existing_tenant = existing.tenant_id;
    }
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let activity = state
        .service
        .store()
        .upsert_points_activity(PointsActivity {
            id,
            name: body.name,
            sku_id: body.sku_id,
            points_cost: body.points_cost,
            stock: body.stock,
            total_stock: body.total_stock,
            per_member_limit: body.per_member_limit,
            status: body.status,
            tenant_id,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "points_activity.upsert",
        &activity.id,
        json!({ "name": activity.name, "sku_id": activity.sku_id }),
    )
    .await?;
    Ok(Json(json!({ "data": activity })))
}

fn promotion_active(activity_tenant: Option<&str>, tenant_id: &str, status: &str) -> bool {
    status == "active" && (activity_tenant == Some(tenant_id) || activity_tenant.is_none())
}

async fn member_group_activities(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let now = now_ms();
    let rows: Vec<GroupActivity> = state
        .service
        .store()
        .list_group_activities()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| {
            promotion_active(row.tenant_id.as_deref(), &principal.tenant_id, &row.status)
                && (row.starts_at_unix_ms == 0 || now >= row.starts_at_unix_ms)
                && (row.ends_at_unix_ms == 0 || now <= row.ends_at_unix_ms)
        })
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn member_start_group(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let record = state
        .service
        .store()
        .start_group(&principal.tenant_id, &principal.member_id, &id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": record })))
}

async fn member_join_group(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let record = state
        .service
        .store()
        .join_group(&principal.tenant_id, &principal.member_id, &id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": record })))
}

async fn member_group_records(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows = state
        .service
        .store()
        .list_group_records(Some(&principal.tenant_id), Some(&principal.member_id))
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn member_group_record(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let view = state.service.store().group_record(&id).await.map_err(map)?;
    if !promotion_active(
        view.activity.tenant_id.as_deref(),
        &principal.tenant_id,
        &view.activity.status,
    ) {
        return Err(WebError::NotFound);
    }
    Ok(Json(json!({ "data": view })))
}

async fn member_claim_group(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<PromotionClaimBody>,
) -> Result<Json<Value>, WebError> {
    let view = state.service.store().group_record(&id).await.map_err(map)?;
    if !promotion_active(
        view.activity.tenant_id.as_deref(),
        &principal.tenant_id,
        &view.activity.status,
    ) || !view
        .members
        .iter()
        .any(|member| member.member_id == principal.member_id)
    {
        return Err(WebError::NotFound);
    }
    if view.record.status != "success" {
        return Err(WebError::Conflict("group is not successful".into()));
    }
    if let Some(existing) = view
        .members
        .iter()
        .find(|member| member.member_id == principal.member_id)
        .and_then(|member| member.order_id.as_deref())
    {
        let order = state
            .service
            .store()
            .get_order(existing)
            .await
            .map_err(map)?
            .ok_or(WebError::NotFound)?;
        return Ok(Json(json!({ "data": order })));
    }
    let order = state
        .service
        .place_order(CheckoutRequest {
            checkout_no: body.checkout_no,
            buyer_id: principal.member_id.clone(),
            items: vec![CheckoutLine {
                sku_id: view.activity.sku_id.clone(),
                quantity: 1,
            }],
            address: body.address,
            remark: body.remark,
            tenant_id: Some(principal.tenant_id.clone()),
            coupon_claim_id: None,
            points_to_use: 0,
            promotion: Some(CheckoutPromotion {
                kind: "group".into(),
                source_id: view.activity.id.clone(),
                sku_id: view.activity.sku_id.clone(),
                unit_price_cents: view.activity.group_price_cents,
                free_shipping: false,
            }),
        })
        .await
        .map_err(map)?
        .into_iter()
        .next()
        .ok_or(WebError::NotFound)?;
    if !promotion_order_matches(
        &order,
        &view.activity.sku_id,
        view.activity.group_price_cents,
    ) {
        return Err(WebError::Conflict(
            "checkout_no already belongs to another order".into(),
        ));
    }
    if let Err(error) = state
        .service
        .store()
        .claim_group_order(&id, &principal.member_id, &order.order.id)
        .await
    {
        let _ = state
            .service
            .store()
            .cancel_order(
                &order.order.id,
                &principal.member_id,
                Some("group claim failed"),
            )
            .await;
        return Err(map(error));
    }
    Ok(Json(json!({ "data": order })))
}

async fn member_bargain_activities(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let now = now_ms();
    let rows: Vec<BargainActivity> = state
        .service
        .store()
        .list_bargain_activities()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| {
            promotion_active(row.tenant_id.as_deref(), &principal.tenant_id, &row.status)
                && (row.starts_at_unix_ms == 0 || now >= row.starts_at_unix_ms)
                && (row.ends_at_unix_ms == 0 || now <= row.ends_at_unix_ms)
        })
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn member_start_bargain(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let record = state
        .service
        .store()
        .start_bargain(&principal.tenant_id, &principal.member_id, &id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": record })))
}

async fn member_help_bargain(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let record = state
        .service
        .store()
        .help_bargain(&principal.tenant_id, &principal.member_id, &id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": record })))
}

async fn member_bargain_records(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows = state
        .service
        .store()
        .list_bargain_records(Some(&principal.tenant_id), Some(&principal.member_id))
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn member_bargain_record(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let view = state
        .service
        .store()
        .bargain_record(&id)
        .await
        .map_err(map)?;
    if !promotion_active(
        view.activity.tenant_id.as_deref(),
        &principal.tenant_id,
        &view.activity.status,
    ) {
        return Err(WebError::NotFound);
    }
    Ok(Json(json!({ "data": view })))
}

async fn member_claim_bargain(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<PromotionClaimBody>,
) -> Result<Json<Value>, WebError> {
    let view = state
        .service
        .store()
        .bargain_record(&id)
        .await
        .map_err(map)?;
    if view.record.member_id != principal.member_id
        || !promotion_active(
            view.activity.tenant_id.as_deref(),
            &principal.tenant_id,
            &view.activity.status,
        )
    {
        return Err(WebError::NotFound);
    }
    if view.record.status != "success" {
        return Err(WebError::Conflict("bargain is not successful".into()));
    }
    if let Some(existing) = view.record.order_id.as_deref() {
        let order = state
            .service
            .store()
            .get_order(existing)
            .await
            .map_err(map)?
            .ok_or(WebError::NotFound)?;
        return Ok(Json(json!({ "data": order })));
    }
    let order = state
        .service
        .place_order(CheckoutRequest {
            checkout_no: body.checkout_no,
            buyer_id: principal.member_id.clone(),
            items: vec![CheckoutLine {
                sku_id: view.activity.sku_id.clone(),
                quantity: 1,
            }],
            address: body.address,
            remark: body.remark,
            tenant_id: Some(principal.tenant_id.clone()),
            coupon_claim_id: None,
            points_to_use: 0,
            promotion: Some(CheckoutPromotion {
                kind: "bargain".into(),
                source_id: view.activity.id.clone(),
                sku_id: view.activity.sku_id.clone(),
                unit_price_cents: view.record.current_price_cents,
                free_shipping: false,
            }),
        })
        .await
        .map_err(map)?
        .into_iter()
        .next()
        .ok_or(WebError::NotFound)?;
    if !promotion_order_matches(
        &order,
        &view.activity.sku_id,
        view.record.current_price_cents,
    ) {
        return Err(WebError::Conflict(
            "checkout_no already belongs to another order".into(),
        ));
    }
    if let Err(error) = state
        .service
        .store()
        .claim_bargain_order(&id, &principal.member_id, &order.order.id)
        .await
    {
        let _ = state
            .service
            .store()
            .cancel_order(
                &order.order.id,
                &principal.member_id,
                Some("bargain claim failed"),
            )
            .await;
        return Err(map(error));
    }
    Ok(Json(json!({ "data": order })))
}

async fn member_points_activities(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows: Vec<PointsActivity> = state
        .service
        .store()
        .list_points_activities()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| promotion_active(row.tenant_id.as_deref(), &principal.tenant_id, &row.status))
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn member_redeem_points(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<PromotionClaimBody>,
) -> Result<Json<Value>, WebError> {
    let order = state
        .service
        .store()
        .redeem_points(
            &principal.tenant_id,
            &principal.member_id,
            &id,
            &body.checkout_no,
            body.address,
            body.remark,
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": order })))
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
        .with_state(state);
    MemberRouterContribution::new(router, catalog)
}
