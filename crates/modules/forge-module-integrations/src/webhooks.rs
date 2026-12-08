//! Public payment webhooks, payment intent, and typed host slots.

use crate::payment_events::{PaymentEventStatus, SharedPaymentEvents};
use crate::payment_verify::{
    assert_amount_match, decrypt_wechat_resource, parse_alipay_settlement, parse_wechat_settlement,
    verify_alipay_rsa2, verify_wechat_pay_v3, SettlementNotice,
};
use crate::routes::IntegrationsHttpState;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_jobs::{JobEnvelope, JobQueue};
use forge_kernel::payment_dry_run;
use forge_web_axum::{
    record_domain_failure, PublicRouterContribution, RouteCatalog, WebError, DOMAIN_WEBHOOK,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

/// Host binds this when member module is enabled so payment intents require `mbr_` sessions.
#[async_trait::async_trait]
pub trait PaymentMemberAuth: Send + Sync {
    async fn require_member_id(&self, bearer_token: &str) -> Result<String, String>;
}

#[derive(Clone)]
pub struct PaymentMemberAuthSlot(pub Option<Arc<dyn PaymentMemberAuth>>);

pub type SharedPaymentMemberAuth = Option<Arc<dyn PaymentMemberAuth>>;

/// Optional host job queue so payment webhooks can enqueue `payment.settled`.
#[derive(Clone)]
pub struct PaymentJobQueueSlot(pub Option<Arc<dyn JobQueue>>);

pub type SharedPaymentJobQueue = Option<Arc<dyn JobQueue>>;

const PAYMENT_TIMESTAMP_SKEW_SECS: i64 = 300;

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
        Err(error) => {
            tracing::warn!(
                target: "forge.payment",
                provider,
                event_id,
                error = %error,
                "failed to enqueue payment.settled"
            );
            events
                .mark_enqueue_failed(provider, event_id, &error.to_string())
                .await
                .map_err(WebError::Internal)?;
            Err(WebError::Unavailable(format!(
                "payment.settled enqueue failed: {error}"
            )))
        }
    }
}

fn unavailable_missing_key(field: &str) -> WebError {
    WebError::Unavailable(format!(
        "{field} required for live payment verify (or set FORGE_PAYMENT_DRY_RUN=1 on loopback)"
    ))
}

fn unix_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn ensure_timestamp_fresh(raw: &str) -> Result<(), String> {
    let timestamp: i64 = raw
        .parse()
        .map_err(|_| "invalid payment timestamp".to_string())?;
    if (unix_now_secs() - timestamp).abs() > PAYMENT_TIMESTAMP_SKEW_SECS {
        return Err(format!(
            "payment timestamp outside ±{PAYMENT_TIMESTAMP_SKEW_SECS}s window"
        ));
    }
    Ok(())
}

fn header_str(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex_encode(&Sha256::digest(bytes))
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    out
}

fn percent_decode(value: &str) -> String {
    let mut out = Vec::with_capacity(value.len());
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let high = (bytes[index + 1] as char).to_digit(16);
                let low = (bytes[index + 2] as char).to_digit(16);
                if let (Some(high), Some(low)) = (high, low) {
                    out.push((high * 16 + low) as u8);
                    index += 3;
                } else {
                    out.push(b'%');
                    index += 1;
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn plain_text(body: &'static str) -> Response {
    let mut response = (StatusCode::OK, body).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

fn extract_bearer(headers: &HeaderMap) -> Result<String, WebError> {
    let raw = headers
        .get(header::AUTHORIZATION)
        .ok_or_else(|| WebError::Unauthorized("missing bearer".into()))?;
    let value = raw
        .to_str()
        .map_err(|_| WebError::Unauthorized("bad auth header".into()))?;
    value
        .strip_prefix("Bearer ")
        .or_else(|| value.strip_prefix("bearer "))
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .ok_or_else(|| WebError::Unauthorized("missing bearer".into()))
}

async fn wechat_pay_notify(
    State(state): State<IntegrationsHttpState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, WebError> {
    let row = state
        .connections
        .get("wechat_pay")
        .await
        .map_err(WebError::Internal)?
        .filter(|row| row.enabled);
    if row.is_none() && !payment_dry_run() {
        return Err(WebError::BadRequest("wechat_pay not enabled".into()));
    }

    if !payment_dry_run() {
        let timestamp = header_str(&headers, "wechatpay-timestamp").ok_or_else(|| {
            webhook_reject(WebError::Unauthorized("missing wechatpay-timestamp".into()))
        })?;
        ensure_timestamp_fresh(&timestamp)
            .map_err(|error| webhook_reject(WebError::Unauthorized(error)))?;
        let nonce = header_str(&headers, "wechatpay-nonce").ok_or_else(|| {
            webhook_reject(WebError::Unauthorized("missing wechatpay-nonce".into()))
        })?;
        let signature = header_str(&headers, "wechatpay-signature").ok_or_else(|| {
            webhook_reject(WebError::Unauthorized("missing wechatpay-signature".into()))
        })?;
        let _serial = header_str(&headers, "wechatpay-serial").ok_or_else(|| {
            webhook_reject(WebError::Unauthorized("missing wechatpay-serial".into()))
        })?;
        let platform_key = state
            .connections
            .secret("wechat_pay", "platform_public_key")
            .await
            .map_err(WebError::Internal)?
            .filter(|key| !key.is_empty())
            .ok_or_else(|| unavailable_missing_key("wechat_pay.platform_public_key"))?;
        verify_wechat_pay_v3(&platform_key, &timestamp, &nonce, &body, &signature)
            .map_err(|error| webhook_reject(WebError::Unauthorized(error)))?;
    }

    let payload: Value = serde_json::from_slice(&body)
        .unwrap_or_else(|_| json!({ "raw_sha256": sha256_hex(&body) }));
    let notice = if payment_dry_run() {
        if let Some(resource) = payload
            .get("resource")
            .filter(|resource| resource.get("ciphertext").is_none())
        {
            parse_wechat_settlement(resource).map_err(WebError::BadRequest)?
        } else if payload.get("out_trade_no").is_some() {
            parse_wechat_settlement(&payload).map_err(WebError::BadRequest)?
        } else if let Some(resource) = payload.get("resource") {
            decrypt_wechat_settlement(&state, resource).await?
        } else {
            return Err(WebError::BadRequest(
                "wechat notify missing settlement resource".into(),
            ));
        }
    } else {
        let resource = payload
            .get("resource")
            .ok_or_else(|| WebError::BadRequest("wechat notify missing resource".into()))?;
        decrypt_wechat_settlement(&state, resource).await?
    };

    let expected = payload.get("expected_amount_cents").and_then(Value::as_u64);
    assert_amount_match(&notice, expected).map_err(WebError::BadRequest)?;
    let event_id = payload
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or(&notice.out_trade_no)
        .to_string();
    let summary = payload.to_string();
    let fresh = state
        .events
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
        enqueue_payment_settled(
            &state.events,
            &state.queue,
            "wechat_pay",
            &event_id,
            &notice,
        )
        .await?;
    }
    Ok(Json(json!({ "code": "SUCCESS", "message": "成功" })))
}

async fn decrypt_wechat_settlement(
    state: &IntegrationsHttpState,
    resource: &Value,
) -> Result<SettlementNotice, WebError> {
    let api_key = state
        .connections
        .secret("wechat_pay", "api_v3_key")
        .await
        .map_err(WebError::Internal)?
        .filter(|key| !key.is_empty())
        .ok_or_else(|| unavailable_missing_key("wechat_pay.api_v3_key"))?;
    let associated = resource
        .get("associated_data")
        .and_then(Value::as_str)
        .unwrap_or("transaction");
    let nonce = resource
        .get("nonce")
        .and_then(Value::as_str)
        .ok_or_else(|| WebError::BadRequest("resource.nonce required".into()))?;
    let ciphertext = resource
        .get("ciphertext")
        .and_then(Value::as_str)
        .ok_or_else(|| WebError::BadRequest("resource.ciphertext required".into()))?;
    let plain = decrypt_wechat_resource(&api_key, associated, nonce, ciphertext)
        .map_err(WebError::BadRequest)?;
    let decrypted: Value =
        serde_json::from_slice(&plain).map_err(|error| WebError::BadRequest(error.to_string()))?;
    parse_wechat_settlement(&decrypted).map_err(WebError::BadRequest)
}

async fn alipay_notify(
    State(state): State<IntegrationsHttpState>,
    body: Bytes,
) -> Result<Response, WebError> {
    let row = state
        .connections
        .get("alipay")
        .await
        .map_err(WebError::Internal)?
        .filter(|row| row.enabled);
    if row.is_none() && !payment_dry_run() {
        return Err(WebError::BadRequest("alipay not enabled".into()));
    }

    let mut params = BTreeMap::new();
    if let Ok(value) = serde_json::from_slice::<Value>(&body) {
        if let Some(object) = value.as_object() {
            for (key, value) in object {
                params.insert(
                    key.clone(),
                    value
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| value.to_string()),
                );
            }
        }
    } else {
        let body = String::from_utf8_lossy(&body);
        for pair in body.split('&') {
            let mut parts = pair.splitn(2, '=');
            let key = percent_decode(parts.next().unwrap_or(""));
            let value = percent_decode(parts.next().unwrap_or(""));
            if !key.is_empty() {
                params.insert(key, value);
            }
        }
    }

    if !payment_dry_run() {
        let public_key = state
            .connections
            .secret("alipay", "alipay_public_key")
            .await
            .map_err(WebError::Internal)?
            .filter(|key| !key.is_empty())
            .ok_or_else(|| unavailable_missing_key("alipay.alipay_public_key"))?;
        verify_alipay_rsa2(&public_key, &params)
            .map_err(|error| webhook_reject(WebError::Unauthorized(error)))?;
    }

    let notice = parse_alipay_settlement(&params).map_err(WebError::BadRequest)?;
    let expected = params
        .get("expected_amount_cents")
        .and_then(|value| value.parse::<u64>().ok());
    assert_amount_match(&notice, expected).map_err(WebError::BadRequest)?;
    let event_id = params
        .get("trade_no")
        .cloned()
        .unwrap_or_else(|| notice.out_trade_no.clone());
    let summary = serde_json::to_string(&params).unwrap_or_default();
    let fresh = state
        .events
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
        enqueue_payment_settled(&state.events, &state.queue, "alipay", &event_id, &notice).await?;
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
    State(state): State<IntegrationsHttpState>,
    headers: HeaderMap,
    Json(body): Json<PaymentIntentIn>,
) -> Result<Json<Value>, WebError> {
    let Some(auth) = state.member_auth.as_ref() else {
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
    let row = state
        .connections
        .get(provider)
        .await
        .map_err(WebError::Internal)?;
    let enabled = row.as_ref().is_some_and(|row| row.enabled);
    if !enabled && !payment_dry_run() {
        return Err(WebError::BadRequest(format!("{provider} not enabled")));
    }
    let prepay_id = if payment_dry_run() || !enabled {
        format!("dry_{}", Uuid::new_v4())
    } else {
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

fn route_catalog() -> RouteCatalog {
    RouteCatalog::new()
        .route(http::Method::POST, "/webhooks/payment/wechat_pay")
        .route(http::Method::POST, "/webhooks/payment/alipay")
        .route(http::Method::GET, "/webhooks/payment/{provider}")
        .route(http::Method::POST, "/member/payments/intent")
}

pub fn public_routes(state: IntegrationsHttpState) -> PublicRouterContribution {
    let catalog = route_catalog();
    let router = Router::new()
        .route("/webhooks/payment/wechat_pay", post(wechat_pay_notify))
        .route("/webhooks/payment/alipay", post(alipay_notify))
        .route("/webhooks/payment/{provider}", get(webhook_info))
        .route("/member/payments/intent", post(payment_intent))
        .with_state(state);
    PublicRouterContribution::new(router, catalog)
}

#[cfg(test)]
mod tests {
    use super::route_catalog;

    #[test]
    fn public_payment_routes_are_catalogued() {
        let routes = route_catalog();
        for key in [
            "POST /webhooks/payment/wechat_pay",
            "POST /webhooks/payment/alipay",
            "GET /webhooks/payment/{provider}",
            "POST /member/payments/intent",
        ] {
            assert!(routes.routes().contains_key(key), "missing route {key}");
        }
    }
}
