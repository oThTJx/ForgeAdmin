//! Public payment webhooks + C-end payment intent.

use crate::payment_events::{PaymentEventStatus, SharedPaymentEvents};
use crate::payment_verify::{
    assert_amount_match, decrypt_wechat_resource, parse_alipay_settlement, parse_wechat_settlement,
    verify_alipay_rsa2, verify_wechat_pay_v3, SettlementNotice,
};
use crate::routes::SharedConnections;
use forge_jobs::{JobEnvelope, JobQueue};
use forge_kernel::payment_dry_run;
use forge_web::{
    record_domain_failure, FromRequest, HandlerFn, HandlerFnBody, Headers, Inject, Json, Path,
    Router, WebError, WebResponse, WebResult, DOMAIN_WEBHOOK,
};
use http::{header, HeaderValue, StatusCode};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use uuid::Uuid;

/// Host binds this when member module is enabled so payment intents require `mbr_` sessions.
#[async_trait::async_trait]
pub trait PaymentMemberAuth: Send + Sync {
    async fn require_member_id(&self, bearer_token: &str) -> Result<String, String>;
}

pub struct PaymentMemberAuthSlot(pub Option<Arc<dyn PaymentMemberAuth>>);

pub type SharedPaymentMemberAuth = Option<Arc<dyn PaymentMemberAuth>>;

/// Optional host job queue so payment webhooks can enqueue `payment.settled`.
pub struct PaymentJobQueueSlot(pub Option<Arc<dyn JobQueue>>);

pub type SharedPaymentJobQueue = Option<Arc<dyn JobQueue>>;

fn webhook_reject(err: WebError) -> WebError {
    record_domain_failure(DOMAIN_WEBHOOK);
    err
}

async fn enqueue_payment_settled(
    events: &SharedPaymentEvents,
    queue: &SharedPaymentJobQueue,
    provider: &str,
    event_id: &str,
    notice: &SettlementNotice,
) -> Result<(), WebError> {
    let Some(queue) = queue.as_ref() else {
        events
            .mark_enqueue_failed(provider, event_id, "payment job queue not bound")
            .await
            .map_err(WebError::Internal)?;
        return Err(WebError::Unavailable("payment job queue not bound".into()));
    };
    let payload = json!({
        "provider": provider,
        "event_id": event_id,
        "out_trade_no": notice.out_trade_no,
        "amount_cents": notice.amount_cents,
        "trade_state": notice.trade_state,
    });
    match queue
        .enqueue(JobEnvelope::new("payment.settled", payload))
        .await
    {
        Ok(_) => {
            events
                .mark_enqueued(provider, event_id)
                .await
                .map_err(WebError::Internal)?;
            Ok(())
        }
        Err(e) => {
            tracing::warn!(
                target: "forge.payment",
                provider,
                event_id,
                error = %e,
                "failed to enqueue payment.settled"
            );
            events
                .mark_enqueue_failed(provider, event_id, &e.to_string())
                .await
                .map_err(WebError::Internal)?;
            Err(WebError::Unavailable(format!(
                "payment.settled enqueue failed: {e}"
            )))
        }
    }
}

fn unavailable_missing_key(field: &str) -> WebError {
    WebError::Unavailable(format!(
        "{field} required for live payment verify (or set FORGE_PAYMENT_DRY_RUN=1 on loopback)"
    ))
}

/// Reject WeChat Pay timestamps older/newer than this window (seconds).
const PAYMENT_TIMESTAMP_SKEW_SECS: i64 = 300;

fn unix_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn ensure_timestamp_fresh(raw: &str) -> Result<(), String> {
    let ts: i64 = raw
        .parse()
        .map_err(|_| "invalid payment timestamp".to_string())?;
    let now = unix_now_secs();
    if (now - ts).abs() > PAYMENT_TIMESTAMP_SKEW_SECS {
        return Err(format!(
            "payment timestamp outside ±{PAYMENT_TIMESTAMP_SKEW_SECS}s window"
        ));
    }
    Ok(())
}

/// Raw request body (JSON or form).
pub struct RawBody(pub bytes::Bytes);

impl FromRequest for RawBody {
    fn from_request<'a>(
        env: &'a mut forge_web::RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>> {
        Box::pin(async move { Ok(RawBody(env.body.clone())) })
    }
}

fn header_str(headers: &http::HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex_encode(&Sha256::digest(bytes))
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

fn plain_text(body: &'static str) -> WebResponse {
    let mut res = WebResponse::new(StatusCode::OK);
    res.headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    res.body = forge_web::ResponseBody::Bytes(bytes::Bytes::from_static(body.as_bytes()));
    res
}

fn extract_bearer(headers: &http::HeaderMap) -> Result<String, WebError> {
    let raw = headers
        .get(http::header::AUTHORIZATION)
        .ok_or_else(|| WebError::Unauthorized("missing bearer".into()))?;
    let s = raw
        .to_str()
        .map_err(|_| WebError::Unauthorized("bad auth header".into()))?;
    s.strip_prefix("Bearer ")
        .or_else(|| s.strip_prefix("bearer "))
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .ok_or_else(|| WebError::Unauthorized("missing bearer".into()))
}

async fn wechat_pay_notify(
    Inject(store): Inject<SharedConnections>,
    Inject(events): Inject<SharedPaymentEvents>,
    Inject(queue): Inject<SharedPaymentJobQueue>,
    Headers(headers): Headers,
    RawBody(body): RawBody,
) -> Result<Json<Value>, WebError> {
    let row = store
        .get("wechat_pay")
        .await
        .map_err(WebError::Internal)?
        .filter(|r| r.enabled);
    if row.is_none() && !payment_dry_run() {
        return Err(WebError::BadRequest("wechat_pay not enabled".into()));
    }

    let timestamp = header_str(&headers, "wechatpay-timestamp");
    let nonce = header_str(&headers, "wechatpay-nonce");
    let signature = header_str(&headers, "wechatpay-signature");
    let serial = header_str(&headers, "wechatpay-serial");

    if payment_dry_run() {
        // Loopback-only override: accept without signature; still record idempotency.
    } else {
        let timestamp = timestamp.ok_or_else(|| {
            webhook_reject(WebError::Unauthorized("missing wechatpay-timestamp".into()))
        })?;
        ensure_timestamp_fresh(&timestamp)
            .map_err(|e| webhook_reject(WebError::Unauthorized(e)))?;
        let nonce = nonce.ok_or_else(|| {
            webhook_reject(WebError::Unauthorized("missing wechatpay-nonce".into()))
        })?;
        let signature = signature.ok_or_else(|| {
            webhook_reject(WebError::Unauthorized("missing wechatpay-signature".into()))
        })?;
        let _serial = serial.ok_or_else(|| {
            webhook_reject(WebError::Unauthorized("missing wechatpay-serial".into()))
        })?;
        let platform_key = store
            .secret("wechat_pay", "platform_public_key")
            .await
            .map_err(WebError::Internal)?
            .filter(|s| !s.is_empty())
            .ok_or_else(|| unavailable_missing_key("wechat_pay.platform_public_key"))?;
        verify_wechat_pay_v3(&platform_key, &timestamp, &nonce, &body, &signature)
            .map_err(|e| webhook_reject(WebError::Unauthorized(e)))?;
    }

    let payload: Value = serde_json::from_slice(&body)
        .unwrap_or_else(|_| json!({ "raw_sha256": sha256_hex(&body) }));

    let notice = if payment_dry_run() {
        // Dry-run accepts plaintext resource or top-level settlement fields.
        if let Some(resource) = payload
            .get("resource")
            .filter(|r| r.get("ciphertext").is_none())
        {
            parse_wechat_settlement(resource).map_err(WebError::BadRequest)?
        } else if payload.get("out_trade_no").is_some() {
            parse_wechat_settlement(&payload).map_err(WebError::BadRequest)?
        } else if let Some(resource) = payload.get("resource") {
            // Encrypted resource even in dry-run when ciphertext present.
            let api_key = store
                .secret("wechat_pay", "api_v3_key")
                .await
                .map_err(WebError::Internal)?
                .filter(|s| !s.is_empty())
                .ok_or_else(|| unavailable_missing_key("wechat_pay.api_v3_key"))?;
            let associated = resource
                .get("associated_data")
                .and_then(|v| v.as_str())
                .unwrap_or("transaction");
            let nonce = resource
                .get("nonce")
                .and_then(|v| v.as_str())
                .ok_or_else(|| WebError::BadRequest("resource.nonce required".into()))?;
            let ciphertext = resource
                .get("ciphertext")
                .and_then(|v| v.as_str())
                .ok_or_else(|| WebError::BadRequest("resource.ciphertext required".into()))?;
            let plain = decrypt_wechat_resource(&api_key, associated, nonce, ciphertext)
                .map_err(WebError::BadRequest)?;
            let decrypted: Value =
                serde_json::from_slice(&plain).map_err(|e| WebError::BadRequest(e.to_string()))?;
            parse_wechat_settlement(&decrypted).map_err(WebError::BadRequest)?
        } else {
            return Err(WebError::BadRequest(
                "wechat notify missing settlement resource".into(),
            ));
        }
    } else {
        let api_key = store
            .secret("wechat_pay", "api_v3_key")
            .await
            .map_err(WebError::Internal)?
            .filter(|s| !s.is_empty())
            .ok_or_else(|| unavailable_missing_key("wechat_pay.api_v3_key"))?;
        let resource = payload
            .get("resource")
            .ok_or_else(|| WebError::BadRequest("wechat notify missing resource".into()))?;
        let associated = resource
            .get("associated_data")
            .and_then(|v| v.as_str())
            .unwrap_or("transaction");
        let nonce = resource
            .get("nonce")
            .and_then(|v| v.as_str())
            .ok_or_else(|| WebError::BadRequest("resource.nonce required".into()))?;
        let ciphertext = resource
            .get("ciphertext")
            .and_then(|v| v.as_str())
            .ok_or_else(|| WebError::BadRequest("resource.ciphertext required".into()))?;
        let plain = decrypt_wechat_resource(&api_key, associated, nonce, ciphertext)
            .map_err(WebError::BadRequest)?;
        let decrypted: Value =
            serde_json::from_slice(&plain).map_err(|e| WebError::BadRequest(e.to_string()))?;
        parse_wechat_settlement(&decrypted).map_err(WebError::BadRequest)?
    };

    let expected = payload
        .get("expected_amount_cents")
        .and_then(|v| v.as_u64());
    assert_amount_match(&notice, expected).map_err(WebError::BadRequest)?;

    let event_id = payload
        .get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| notice.out_trade_no.clone());

    let summary = payload.to_string();
    let fresh = events
        .claim_settlement(crate::SettlementClaim {
            provider: "wechat_pay",
            event_id: &event_id,
            summary: &summary,
            out_trade_no: Some(&notice.out_trade_no),
            amount_cents: Some(notice.amount_cents),
            trade_state: Some(&notice.trade_state),
            status: PaymentEventStatus::Claimed,
        })
        .await
        .map_err(WebError::Internal)?;
    tracing::info!(
        target: "forge.payment",
        provider = "wechat_pay",
        event_id = %event_id,
        fresh,
        dry_run = payment_dry_run(),
        "payment webhook"
    );
    if fresh {
        enqueue_payment_settled(&events, &queue, "wechat_pay", &event_id, &notice).await?;
    }

    Ok(Json(json!({
        "code": "SUCCESS",
        "message": "成功"
    })))
}

async fn alipay_notify(
    Inject(store): Inject<SharedConnections>,
    Inject(events): Inject<SharedPaymentEvents>,
    Inject(queue): Inject<SharedPaymentJobQueue>,
    RawBody(body): RawBody,
) -> Result<WebResponse, WebError> {
    let row = store
        .get("alipay")
        .await
        .map_err(WebError::Internal)?
        .filter(|r| r.enabled);
    if row.is_none() && !payment_dry_run() {
        return Err(WebError::BadRequest("alipay not enabled".into()));
    }

    let body_str = String::from_utf8_lossy(&body);
    let mut params = BTreeMap::new();
    if let Ok(v) = serde_json::from_slice::<Value>(&body) {
        if let Some(obj) = v.as_object() {
            for (k, val) in obj {
                params.insert(
                    k.clone(),
                    val.as_str()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| val.to_string()),
                );
            }
        }
    } else {
        for pair in body_str.split('&') {
            let mut it = pair.splitn(2, '=');
            let k = forge_web::percent_decode(it.next().unwrap_or(""));
            let v = forge_web::percent_decode(it.next().unwrap_or(""));
            if !k.is_empty() {
                params.insert(k, v);
            }
        }
    }

    if !payment_dry_run() {
        let pub_key = store
            .secret("alipay", "alipay_public_key")
            .await
            .map_err(WebError::Internal)?
            .filter(|s| !s.is_empty())
            .ok_or_else(|| unavailable_missing_key("alipay.alipay_public_key"))?;
        verify_alipay_rsa2(&pub_key, &params)
            .map_err(|e| webhook_reject(WebError::Unauthorized(e)))?;
    }

    let notice = parse_alipay_settlement(&params).map_err(WebError::BadRequest)?;
    let expected = params
        .get("expected_amount_cents")
        .and_then(|s| s.parse::<u64>().ok());
    assert_amount_match(&notice, expected).map_err(WebError::BadRequest)?;

    let event_id = params
        .get("trade_no")
        .cloned()
        .unwrap_or_else(|| notice.out_trade_no.clone());
    let summary = serde_json::to_string(&params).unwrap_or_default();
    let fresh = events
        .claim_settlement(crate::SettlementClaim {
            provider: "alipay",
            event_id: &event_id,
            summary: &summary,
            out_trade_no: Some(&notice.out_trade_no),
            amount_cents: Some(notice.amount_cents),
            trade_state: Some(&notice.trade_state),
            status: PaymentEventStatus::Claimed,
        })
        .await
        .map_err(WebError::Internal)?;
    tracing::info!(
        target: "forge.payment",
        provider = "alipay",
        event_id = %event_id,
        fresh,
        dry_run = payment_dry_run(),
        "payment webhook"
    );
    if fresh {
        enqueue_payment_settled(&events, &queue, "alipay", &event_id, &notice).await?;
    }

    Ok(plain_text("success"))
}

#[derive(Deserialize)]
struct PaymentIntentIn {
    provider: String,
    amount_cents: u64,
    out_trade_no: String,
    description: Option<String>,
}

async fn payment_intent(
    Headers(headers): Headers,
    Inject(store): Inject<SharedConnections>,
    Inject(auth): Inject<SharedPaymentMemberAuth>,
    Json(body): Json<PaymentIntentIn>,
) -> Result<Json<Value>, WebError> {
    let Some(auth) = auth.as_ref() else {
        return Err(WebError::Unavailable(
            "member auth required for payment intent (enable forge.module.member)".into(),
        ));
    };
    let token = extract_bearer(&headers)?;
    let member_id = auth
        .require_member_id(&token)
        .await
        .map_err(WebError::Unauthorized)?;

    let provider = body.provider.trim();
    if !matches!(provider, "wechat_pay" | "alipay") {
        return Err(WebError::BadRequest(
            "provider must be wechat_pay|alipay".into(),
        ));
    }
    if body.out_trade_no.trim().is_empty() || body.amount_cents == 0 {
        return Err(WebError::BadRequest(
            "out_trade_no and amount_cents required".into(),
        ));
    }
    let row = store.get(provider).await.map_err(WebError::Internal)?;
    let enabled = row.as_ref().map(|r| r.enabled).unwrap_or(false);
    if !enabled && !payment_dry_run() {
        return Err(WebError::BadRequest(format!("{provider} not enabled")));
    }
    let prepay_id = if payment_dry_run() || !enabled {
        format!("dry_{}", Uuid::new_v4())
    } else {
        // Live prepay belongs in a payment adapter; refuse rather than fake success.
        return Err(WebError::Unavailable(
            "live prepay adapter not bound; set FORGE_PAYMENT_DRY_RUN=1 or implement provider prepay"
                .into(),
        ));
    };
    Ok(Json(json!({
        "provider": provider,
        "out_trade_no": body.out_trade_no,
        "amount_cents": body.amount_cents,
        "description": body.description,
        "prepay_id": prepay_id,
        "member_id": member_id,
        "dry_run": payment_dry_run(),
        "notify_path": format!("/webhooks/payment/{provider}"),
    })))
}

pub(crate) fn public_routes() -> Router {
    Router::new()
        .post(
            "/webhooks/payment/wechat_pay",
            HandlerFnBody::new(wechat_pay_notify),
        )
        .post(
            "/webhooks/payment/alipay",
            HandlerFnBody::new(alipay_notify),
        )
        .post(
            "/member/payments/intent",
            HandlerFnBody::new(payment_intent),
        )
        .get("/webhooks/payment/{provider}", HandlerFn::new(webhook_info))
}

async fn webhook_info(Path(provider): Path<String>) -> Result<Json<Value>, WebError> {
    if !matches!(provider.as_str(), "wechat_pay" | "alipay") {
        return Err(WebError::NotFound);
    }
    Ok(Json(json!({
        "provider": provider,
        "method": "POST",
        "dry_run": payment_dry_run(),
        "dry_run_default": false,
        "dry_run_env": "FORGE_PAYMENT_DRY_RUN",
        "dry_run_requires": "loopback bind + explicit env=1",
        "verify": match provider.as_str() {
            "wechat_pay" => "RSA-SHA256 over timestamp\\nnonce\\nbody\\n with platform_public_key; ±300s skew",
            "alipay" => "RSA2 over sorted params with alipay_public_key",
            _ => "",
        },
    })))
}
