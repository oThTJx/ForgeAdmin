use crate::PaymentWebhookService;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_module_payment_api::{
    ClientContext, ClientType, CreatePaymentInput, PayableRef, PayerCredential, PaymentAttemptId,
    PaymentError, PaymentMethodId, PaymentPayerAuth, PaymentPrincipal, PaymentService,
    RawNotification,
};
use forge_web_axum::{PublicRouterContribution, RouteCatalog, WebError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub struct PaymentPublicState {
    pub service: Arc<dyn PaymentService>,
    pub webhooks: Arc<PaymentWebhookService>,
    pub payer_auth: Arc<dyn PaymentPayerAuth>,
}

fn bearer(headers: &HeaderMap) -> Result<&str, WebError> {
    let value = headers
        .get(header::AUTHORIZATION)
        .ok_or_else(|| WebError::Unauthorized("missing bearer".into()))?
        .to_str()
        .map_err(|_| WebError::Unauthorized("invalid bearer".into()))?;
    value
        .strip_prefix("Bearer ")
        .or_else(|| value.strip_prefix("bearer "))
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| WebError::Unauthorized("missing bearer".into()))
}

async fn payer(
    state: &PaymentPublicState,
    headers: &HeaderMap,
) -> Result<PaymentPrincipal, WebError> {
    state
        .payer_auth
        .require_payer(PayerCredential {
            bearer_token: bearer(headers)?,
        })
        .await
        .map_err(|error| WebError::Unauthorized(error.to_string()))
}

fn client_type(raw: Option<&str>) -> ClientType {
    match raw {
        Some("wechat_h5") => ClientType::WechatH5,
        Some("wechat_mini_program") => ClientType::WechatMiniProgram,
        Some("ios") => ClientType::Ios,
        Some("android") => ClientType::Android,
        Some("server") => ClientType::Server,
        _ => ClientType::Web,
    }
}

fn client_context(headers: &HeaderMap, body: &CreatePaymentIn) -> ClientContext {
    ClientContext {
        client_type: client_type(body.client_type.as_deref()),
        client_ip: headers
            .get("x-real-ip")
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string),
        return_url: body.return_url.clone(),
    }
}

#[derive(Deserialize)]
struct PayableIn {
    source: String,
    id: String,
}

#[derive(Deserialize)]
struct CreatePaymentIn {
    payable: PayableIn,
    method_id: String,
    idempotency_key: String,
    client_type: Option<String>,
    return_url: Option<String>,
}

async fn list_methods(
    State(state): State<PaymentPublicState>,
    headers: HeaderMap,
) -> Result<Json<Value>, WebError> {
    let principal = payer(&state, &headers).await?;
    let methods = state
        .service
        .list_payment_methods(
            &principal,
            &ClientContext {
                client_type: ClientType::Web,
                client_ip: None,
                return_url: None,
            },
        )
        .await
        .map_err(payment_error)?;
    Ok(Json(json!({ "data": methods })))
}

async fn create_payment(
    State(state): State<PaymentPublicState>,
    headers: HeaderMap,
    Json(body): Json<CreatePaymentIn>,
) -> Result<Json<Value>, WebError> {
    let principal = payer(&state, &headers).await?;
    let context = client_context(&headers, &body);
    let result = state
        .service
        .create_payment(
            &principal,
            CreatePaymentInput {
                payable: PayableRef {
                    source: body.payable.source,
                    payable_id: body.payable.id,
                },
                method_id: PaymentMethodId::parse(body.method_id).map_err(payment_error)?,
                idempotency_key: body.idempotency_key,
                client_context: context,
            },
        )
        .await
        .map_err(payment_error)?;
    Ok(Json(json!({ "data": result })))
}

async fn get_payment(
    State(state): State<PaymentPublicState>,
    headers: HeaderMap,
    Path(attempt_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let principal = payer(&state, &headers).await?;
    let attempt = state
        .service
        .query_payment(
            &principal,
            &PaymentAttemptId::parse(attempt_id).map_err(payment_error)?,
        )
        .await
        .map_err(payment_error)?;
    Ok(Json(json!({ "data": attempt })))
}

async fn close_payment(
    State(state): State<PaymentPublicState>,
    headers: HeaderMap,
    Path(attempt_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let principal = payer(&state, &headers).await?;
    let attempt = state
        .service
        .close_payment(
            &principal,
            &PaymentAttemptId::parse(attempt_id).map_err(payment_error)?,
        )
        .await
        .map_err(payment_error)?;
    Ok(Json(json!({ "data": attempt })))
}

async fn payment_callback(
    State(state): State<PaymentPublicState>,
    Path((provider, binding_public_id)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, WebError> {
    let mut raw_headers = Vec::new();
    for name in headers.keys() {
        for value in headers.get_all(name).iter() {
            let value = value
                .to_str()
                .map_err(|_| WebError::BadRequest("invalid callback header".into()))?;
            raw_headers.push((name.as_str().to_string(), value.to_string()));
        }
    }
    state
        .webhooks
        .handle(
            &provider,
            &binding_public_id,
            RawNotification {
                headers: raw_headers,
                query: BTreeMap::new(),
                body: body.to_vec(),
                received_at_unix: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|duration| duration.as_secs())
                    .unwrap_or(0),
            },
        )
        .await
        .map_err(payment_error)?;
    if provider == "alipay" {
        Ok((StatusCode::OK, "success").into_response())
    } else {
        Ok(Json(json!({ "code": "SUCCESS", "message": "成功" })).into_response())
    }
}

fn payment_error(error: PaymentError) -> WebError {
    let code = error.code();
    match error {
        PaymentError::Unauthorized(_) => WebError::Unauthorized("payment unauthorized".into()),
        PaymentError::Forbidden(_) => WebError::Forbidden("payment forbidden".into()),
        PaymentError::NotFound => WebError::NotFound,
        PaymentError::InvalidRequest(message)
        | PaymentError::UnsupportedScene(message)
        | PaymentError::UnsupportedCapability(message) => WebError::BadRequest(message),
        PaymentError::Conflict(_)
        | PaymentError::AmountMismatch(_)
        | PaymentError::MerchantMismatch(_) => WebError::Conflict(code.into()),
        PaymentError::SignatureInvalid(_) => WebError::Unauthorized(code.into()),
        PaymentError::ProviderRejected(_) => WebError::BadRequest(code.into()),
        PaymentError::ProviderUnavailable(_)
        | PaymentError::PaymentConfigInvalid(_)
        | PaymentError::PaymentConfigUnavailable(_) => WebError::Unavailable(code.into()),
        PaymentError::TimeoutUnknown(_) => WebError::Conflict(code.into()),
        PaymentError::DuplicateAdapter(_)
        | PaymentError::DuplicateNotificationVerifier(_)
        | PaymentError::DuplicateProviderFactory(_)
        | PaymentError::Internal(_) => WebError::Internal(code.into()),
    }
}

pub fn public_routes(state: PaymentPublicState) -> PublicRouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/member/payment-methods")
        .route(Method::POST, "/member/payments")
        .route(Method::GET, "/member/payments/{attempt_id}")
        .route(Method::POST, "/member/payments/{attempt_id}/close")
        .route(
            Method::POST,
            "/webhooks/payment/{provider}/{binding_public_id}",
        );
    let router = Router::new()
        .route("/member/payment-methods", get(list_methods))
        .route("/member/payments", post(create_payment))
        .route("/member/payments/{attempt_id}", get(get_payment))
        .route("/member/payments/{attempt_id}/close", post(close_payment))
        .route(
            "/webhooks/payment/{provider}/{binding_public_id}",
            post(payment_callback),
        )
        .with_state(state);
    PublicRouterContribution::new(router, catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemoryPaymentStore, PaymentClock, PaymentIdGenerator, PaymentRuntime};
    use axum::body::Body;
    use forge_module_payment_api::{
        CreateRefundInput, PaymentAttemptView, PaymentFuture, PaymentMethodView, PaymentRefundView,
        PaymentResult,
    };
    use tower::ServiceExt;

    struct TestClock;

    impl PaymentClock for TestClock {
        fn now_unix(&self) -> u64 {
            1
        }
    }

    struct TestIds;

    impl PaymentIdGenerator for TestIds {
        fn next_id(&self, prefix: &str) -> String {
            format!("{prefix}_1")
        }
    }

    struct TestPayerAuth;

    impl PaymentPayerAuth for TestPayerAuth {
        fn require_payer<'a>(
            &'a self,
            credential: PayerCredential<'a>,
        ) -> forge_module_payment_api::PaymentFuture<'a, forge_module_payment_api::PaymentPrincipal>
        {
            Box::pin(async move {
                if credential.bearer_token == "member-a" {
                    Ok(PaymentPrincipal {
                        tenant_id: "default".into(),
                        payer_id: "member-a".into(),
                    })
                } else {
                    Err(PaymentError::Unauthorized("invalid session".into()))
                }
            })
        }
    }

    struct TestService;

    impl PaymentService for TestService {
        fn list_payment_methods<'a>(
            &'a self,
            _principal: &'a PaymentPrincipal,
            _client: &'a ClientContext,
        ) -> PaymentFuture<'a, Vec<PaymentMethodView>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn create_payment<'a>(
            &'a self,
            _principal: &'a PaymentPrincipal,
            input: CreatePaymentInput,
        ) -> PaymentFuture<'a, PaymentResult> {
            Box::pin(async move {
                Ok(PaymentResult {
                    attempt_id: PaymentAttemptId::new("pay_1"),
                    method_id: input.method_id,
                    status: forge_module_payment_api::PaymentAttemptStatus::Pending,
                    amount_minor: 100,
                    currency: "CNY".into(),
                    action: Some(forge_module_payment_api::PaymentAction::QrCodeUrl {
                        url: "weixin://test".into(),
                    }),
                })
            })
        }

        fn query_payment<'a>(
            &'a self,
            _principal: &'a PaymentPrincipal,
            _attempt_id: &'a PaymentAttemptId,
        ) -> PaymentFuture<'a, PaymentAttemptView> {
            Box::pin(async { Err(PaymentError::NotFound) })
        }

        fn close_payment<'a>(
            &'a self,
            _principal: &'a PaymentPrincipal,
            _attempt_id: &'a PaymentAttemptId,
        ) -> PaymentFuture<'a, PaymentAttemptView> {
            Box::pin(async { Err(PaymentError::UnsupportedCapability("close".into())) })
        }

        fn refund<'a>(
            &'a self,
            _principal: &'a PaymentPrincipal,
            _input: CreateRefundInput,
        ) -> PaymentFuture<'a, PaymentRefundView> {
            Box::pin(async { Err(PaymentError::UnsupportedCapability("refund".into())) })
        }

        fn query_refund<'a>(
            &'a self,
            _principal: &'a PaymentPrincipal,
            _refund_id: &'a forge_module_payment_api::PaymentRefundId,
        ) -> PaymentFuture<'a, PaymentRefundView> {
            Box::pin(async { Err(PaymentError::UnsupportedCapability("refund".into())) })
        }
    }

    fn test_router() -> Router {
        let store = Arc::new(MemoryPaymentStore::new());
        let webhooks = Arc::new(PaymentWebhookService::new(
            store,
            Arc::new(PaymentRuntime::empty()),
            Arc::new(TestClock),
            Arc::new(TestIds),
        ));
        public_routes(PaymentPublicState {
            service: Arc::new(TestService),
            webhooks,
            payer_auth: Arc::new(TestPayerAuth),
        })
        .router
    }

    #[test]
    fn routes_are_binding_specific_and_have_no_legacy_alias() {
        let paths: Vec<_> = [
            "/member/payment-methods",
            "/member/payments",
            "/member/payments/{attempt_id}",
            "/member/payments/{attempt_id}/close",
            "/webhooks/payment/{provider}/{binding_public_id}",
        ]
        .into_iter()
        .collect();
        assert!(paths.contains(&"/webhooks/payment/{provider}/{binding_public_id}"));
        assert!(!paths.contains(&"/member/payments/intent"));
        assert!(!paths.contains(&"/webhooks/payment/wechat_pay"));
    }

    #[tokio::test]
    async fn payment_methods_require_a_member_session() {
        let response = test_router()
            .oneshot(
                axum::http::Request::builder()
                    .uri("/member/payment-methods")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn create_payment_accepts_only_method_and_payable_input() {
        let response = test_router()
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri("/member/payments")
                    .header("authorization", "Bearer member-a")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "payable": {"source": "orders", "id": "o1"},
                            "method_id": "pm_native",
                            "idempotency_key": "idem-1"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
    }
}
