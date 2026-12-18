//! Shared harness for mall admin HTTP tests: memory store, real protected
//! router, a recording refund gateway and minimal authenticated sessions.
#![allow(dead_code)]

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
use forge_auth::{AuthSession, CurrentUser, SessionRecord, TenantBinding, UserAccount, UserStatus};
use forge_kernel::core::{AttrMap, Identity};
use forge_module_mall::commerce::{CommerceStore, Coupon};
use forge_module_mall::{
    CheckoutLine, CheckoutRequest, MallHttpState, MallMode, MallService, MemoryCommerceStore,
    Merchant, PaidOrder, Product, Refund, RefundGateway, Sku,
};
use serde_json::{json, Value};
use tower::ServiceExt;

/// One observed gateway refund call.
#[derive(Debug, Clone)]
pub struct RefundCall {
    pub tenant_id: String,
    pub attempt_id: String,
    pub amount_cents: i64,
    pub idempotency_key: String,
    pub reason: Option<String>,
    /// Status of the local refund row while the gateway was executing.
    pub local_status: String,
}

/// Refund gateway double: records every call, optionally declines, and refuses
/// to run unless the local refund row is already durable.
pub struct RecordingGateway {
    store: Arc<dyn CommerceStore>,
    fail: bool,
    calls: Mutex<Vec<RefundCall>>,
}

impl RecordingGateway {
    pub fn new(store: Arc<dyn CommerceStore>, fail: bool) -> Self {
        Self {
            store,
            fail,
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn calls(&self) -> Vec<RefundCall> {
        self.calls.lock().expect("gateway calls").clone()
    }
}

#[async_trait::async_trait]
impl RefundGateway for RecordingGateway {
    async fn refund(
        &self,
        tenant_id: &str,
        attempt_id: &str,
        amount_cents: i64,
        idempotency_key: &str,
        reason: Option<&str>,
    ) -> Result<(), String> {
        let local_status = self
            .store
            .list_refunds(None)
            .await
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|refund| refund.id == idempotency_key)
            .map(|refund| refund.status)
            .ok_or_else(|| format!("refund `{idempotency_key}` is not durably staged"))?;
        self.calls.lock().expect("gateway calls").push(RefundCall {
            tenant_id: tenant_id.to_string(),
            attempt_id: attempt_id.to_string(),
            amount_cents,
            idempotency_key: idempotency_key.to_string(),
            reason: reason.map(str::to_string),
            local_status,
        });
        if self.fail {
            return Err("gateway declined".into());
        }
        Ok(())
    }
}

pub struct Harness {
    pub store: Arc<dyn CommerceStore>,
    pub gateway: Arc<RecordingGateway>,
    pub router: axum::Router,
}

impl Harness {
    /// Tenant-scoped admin surface with a configured refund gateway.
    pub fn tenant_scoped() -> Self {
        Self::build(true, false)
    }

    /// Tenant-scoped admin surface whose gateway declines every refund.
    pub fn tenant_scoped_with_declining_gateway() -> Self {
        Self::build(true, true)
    }

    fn build(tenant_scoped: bool, gateway_fails: bool) -> Self {
        let store: Arc<dyn CommerceStore> = Arc::new(MemoryCommerceStore::new());
        let gateway = Arc::new(RecordingGateway::new(store.clone(), gateway_fails));
        let state = MallHttpState {
            service: Arc::new(MallService::new(
                store.clone(),
                MallMode::Multi,
                "default".into(),
            )),
            audit: Arc::new(MemoryAuditLog::new()) as SharedAudit,
            tenant_scoped,
            refund_gateway: Some(gateway.clone() as Arc<dyn RefundGateway>),
            notifier: None,
            ensured_defaults: Arc::new(Mutex::new(BTreeSet::new())),
        };
        Self {
            store,
            gateway,
            router: forge_module_mall::protected_routes(state).router,
        }
    }

    pub async fn send(&self, request: Request<Body>) -> (StatusCode, Value) {
        let response = self
            .router
            .clone()
            .oneshot(request)
            .await
            .expect("router response");
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body");
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, body)
    }
}

/// Tenant operator: concrete tenant claim, no wildcard grant.
pub fn tenant_operator(tenant: &str) -> CurrentUser {
    principal(
        Some(tenant),
        &[
            "mall.access",
            "mall.merchant.manage",
            "mall.product.manage",
            "mall.order.manage",
            "mall.refund.manage",
        ],
    )
}

/// Platform operator: wildcard grant and no tenant context.
pub fn platform_operator() -> CurrentUser {
    principal(None, &["*"])
}

/// Authenticated operator with no tenant claim at all.
pub fn operator_without_tenant_claim() -> CurrentUser {
    principal(None, &["mall.access", "mall.merchant.manage"])
}

fn principal(tenant: Option<&str>, perms: &[&str]) -> CurrentUser {
    let mut attrs = AttrMap::new();
    if let Some(tenant) = tenant {
        attrs.insert("tenant", tenant);
    }
    let user = UserAccount {
        id: "u-mall".into(),
        username: "ops".into(),
        password: String::new(),
        status: UserStatus::Active,
        permissions: perms.iter().map(|perm| (*perm).to_string()).collect(),
        perm_version: 1,
        deleted: false,
        attrs: attrs.clone(),
        allowed_entries: Vec::new(),
        locale: "en-US".into(),
        is_super_admin: false,
    };
    CurrentUser {
        session_id: "s-mall".into(),
        tenant: tenant
            .map(TenantBinding::tenant)
            .unwrap_or(TenantBinding::Global),
        identity: Identity {
            user_id: Some(user.id.clone()),
            entry: None,
            attrs,
            perm_version: 1,
        },
        user,
        product_id: None,
        effective_permissions: None,
    }
}

fn auth_session(user: &CurrentUser) -> AuthSession {
    AuthSession {
        session: SessionRecord::build(
            user.session_id.clone(),
            user.user.id.clone(),
            user.user.permissions.clone(),
            user.user.perm_version,
            None,
            0,
            None,
            user.tenant.clone(),
            user.product_id.clone(),
        )
        .expect("valid session"),
        user: user.user.clone(),
        identity: user.identity.clone(),
    }
}

pub fn request(method: &str, uri: &str, user: &CurrentUser, body: Value) -> Request<Body> {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header(http::header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("request");
    request.extensions_mut().insert(auth_session(user));
    request
}

pub async fn seed_product(store: &Arc<dyn CommerceStore>, sku_id: &str, price_cents: i64) {
    store.ensure_defaults().await.expect("defaults");
    store
        .upsert_product(
            Product {
                id: format!("{sku_id}-product"),
                merchant_id: "default".into(),
                category_id: Some("default".into()),
                brand_id: None,
                freight_template_id: None,
                title: format!("{sku_id} product"),
                subtitle: None,
                description: None,
                images: Vec::new(),
                status: "on_sale".into(),
                sort: 0,
                sales: 0,
                tax_bps: 0,
                tenant_id: None,
                deleted: false,
                version: 0,
                created_at_unix_ms: 1,
                updated_at_unix_ms: 1,
            },
            vec![Sku {
                id: sku_id.into(),
                product_id: format!("{sku_id}-product"),
                merchant_id: "default".into(),
                code: format!("{sku_id}-CODE"),
                spec: json!({}),
                price_cents,
                compare_at_cents: None,
                cost_cents: None,
                stock: 10,
                reserved: 0,
                status: "active".into(),
                version: 0,
                created_at_unix_ms: 1,
                updated_at_unix_ms: 1,
            }],
            "test",
        )
        .await
        .expect("product");
}

/// Places one paid order and returns its id.
pub async fn paid_order(
    store: &Arc<dyn CommerceStore>,
    checkout_no: &str,
    tenant: Option<&str>,
    buyer: &str,
    sku_id: &str,
    quantity: i32,
    gateway_attempt_id: Option<&str>,
) -> String {
    let amount_cents = 1000 * i64::from(quantity);
    let orders = store
        .place_order(
            CheckoutRequest {
                checkout_no: checkout_no.into(),
                buyer_id: buyer.into(),
                items: vec![CheckoutLine {
                    sku_id: sku_id.into(),
                    quantity,
                }],
                address: json!({"name": "A"}),
                remark: None,
                tenant_id: tenant.map(str::to_string),
                coupon_claim_id: None,
                points_to_use: 0,
                promotion: None,
            },
            Some("default"),
        )
        .await
        .expect("order");
    let order_id = orders[0].order.id.clone();
    store
        .mark_paid(PaidOrder {
            order_id: order_id.clone(),
            provider: "payment_gateway".into(),
            channel: None,
            external_no: Some(format!("{checkout_no}-trade")),
            gateway_attempt_id: gateway_attempt_id.map(str::to_string),
            amount_cents,
            actor: Some("ops".into()),
        })
        .await
        .expect("paid");
    order_id
}

pub async fn stage_refund(
    harness: &Harness,
    user: &CurrentUser,
    order_id: &str,
    amount_cents: i64,
) -> Refund {
    let (status, body) = harness
        .send(request(
            "POST",
            "/admin/mall/refunds",
            user,
            json!({
                "order_id": order_id,
                "amount_cents": amount_cents,
                "reason": "damaged",
            }),
        ))
        .await;
    assert_eq!(status, StatusCode::OK, "stage refund: {body}");
    serde_json::from_value(body["data"].clone()).expect("refund payload")
}

pub async fn decide(harness: &Harness, user: &CurrentUser, refund_id: &str) -> (StatusCode, Value) {
    harness
        .send(request(
            "POST",
            &format!("/admin/mall/refunds/{refund_id}/decide"),
            user,
            json!({ "approve": true }),
        ))
        .await
}

pub async fn refund_status(store: &Arc<dyn CommerceStore>, refund_id: &str) -> String {
    store
        .list_refunds(None)
        .await
        .expect("refunds")
        .into_iter()
        .find(|refund| refund.id == refund_id)
        .map(|refund| refund.status)
        .unwrap_or_else(|| "missing".into())
}

pub async fn order_amounts(store: &Arc<dyn CommerceStore>, order_id: &str) -> (i64, i64, String) {
    let view = store
        .get_order(order_id)
        .await
        .expect("order")
        .expect("order exists");
    (
        view.order.paid_cents,
        view.order.refunded_cents,
        view.order.payment_status,
    )
}

pub async fn merchant_balance(store: &Arc<dyn CommerceStore>, tenant: &str) -> i64 {
    store
        .merchant_balance("default", Some(tenant))
        .await
        .expect("balance")
}

pub async fn global_merchant(store: &Arc<dyn CommerceStore>, id: &str) {
    store
        .upsert_merchant(Merchant {
            id: id.into(),
            name: id.into(),
            status: "active".into(),
            contact_name: None,
            contact_phone: None,
            commission_bps: 0,
            currency: "CNY".into(),
            tenant_id: None,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
        })
        .await
        .expect("merchant");
}

pub async fn tenant_merchant(store: &Arc<dyn CommerceStore>, id: &str, tenant: &str) {
    store
        .upsert_merchant(Merchant {
            id: id.into(),
            name: id.into(),
            status: "active".into(),
            contact_name: None,
            contact_phone: None,
            commission_bps: 0,
            currency: "CNY".into(),
            tenant_id: Some(tenant.into()),
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
        })
        .await
        .expect("merchant");
}

pub async fn global_coupon(store: &Arc<dyn CommerceStore>, id: &str) {
    store
        .upsert_coupon(Coupon {
            id: id.into(),
            code: format!("{id}-CODE"),
            name: id.into(),
            kind: "fixed".into(),
            value: 100,
            min_spend_cents: 0,
            max_discount_cents: None,
            starts_at_unix_ms: 0,
            ends_at_unix_ms: u64::MAX,
            total_quota: 10,
            per_member_limit: 1,
            used_count: 0,
            status: "active".into(),
            currency: "CNY".into(),
            tenant_id: None,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
        })
        .await
        .expect("coupon");
}

pub fn ids(body: &Value) -> Vec<String> {
    body["data"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row["id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}
