//! Alipay adapter. Protocol signing and verification are implemented in this
//! adapter because the reviewed SDK candidates failed build or contract gates.

use base64::Engine;
use forge_module_payment_api::{
    AdapterCapabilities, PaymentAction, PaymentAdapter, PaymentClose, PaymentContext, PaymentError,
    PaymentFuture, PaymentNotificationVerifier, PaymentOrderRequest, PaymentOrderResult,
    PaymentQuery, PaymentQueryResult, PaymentRefundStatus, PaymentScene, PaymentStatus,
    RawNotification, RefundQuery, RefundRequest, RefundResult, VerifiedNotification,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

#[derive(Clone)]
pub struct AlipayCredentials {
    pub app_id: String,
    pub merchant_id: String,
    pub private_key: String,
    pub alipay_public_keys: Vec<String>,
    pub app_cert_sn: Option<String>,
    pub root_cert_sn: Option<String>,
    pub gateway_url: String,
    pub notify_url: String,
    pub sandbox: bool,
}

impl std::fmt::Debug for AlipayCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlipayCredentials")
            .field("app_id", &self.app_id)
            .field("merchant_id", &self.merchant_id)
            .field("private_key", &"[REDACTED]")
            .field(
                "alipay_public_keys",
                &format!("{} keys", self.alipay_public_keys.len()),
            )
            .field("app_cert_sn", &self.app_cert_sn)
            .field("root_cert_sn", &self.root_cert_sn)
            .field("gateway_url", &self.gateway_url)
            .field("notify_url", &self.notify_url)
            .field("sandbox", &self.sandbox)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct AlipayHttpRequest {
    pub url: String,
    pub form: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct AlipayHttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

pub trait AlipayTransport: Send + Sync {
    fn send<'a>(&'a self, request: AlipayHttpRequest) -> PaymentFuture<'a, AlipayHttpResponse>;
}

pub struct ReqwestAlipayTransport {
    client: reqwest::Client,
}

impl ReqwestAlipayTransport {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .map_err(|error| error.to_string())?,
        })
    }
}

impl AlipayTransport for ReqwestAlipayTransport {
    fn send<'a>(&'a self, request: AlipayHttpRequest) -> PaymentFuture<'a, AlipayHttpResponse> {
        Box::pin(async move {
            let response = self
                .client
                .post(request.url)
                .form(&request.form)
                .send()
                .await
                .map_err(|error| {
                    if error.is_timeout() || error.is_connect() {
                        PaymentError::TimeoutUnknown("Alipay transport outcome is unknown".into())
                    } else {
                        PaymentError::ProviderUnavailable("Alipay transport failed".into())
                    }
                })?;
            let status = response.status().as_u16();
            let body = response
                .bytes()
                .await
                .map_err(|_| {
                    PaymentError::TimeoutUnknown("Alipay response read was interrupted".into())
                })?
                .to_vec();
            Ok(AlipayHttpResponse { status, body })
        })
    }
}

pub struct AlipayAdapter {
    signer: Arc<AlipaySigner>,
    transport: Arc<dyn AlipayTransport>,
    app_id: String,
    merchant_id: String,
    gateway_url: String,
    notify_url: String,
    app_cert_sn: Option<String>,
    root_cert_sn: Option<String>,
    scene: PaymentScene,
}

struct AlipaySigner {
    private_key: rsa::RsaPrivateKey,
    public_keys: Vec<rsa::RsaPublicKey>,
}

impl AlipayAdapter {
    pub fn from_credentials(
        credentials: AlipayCredentials,
        transport: Arc<dyn AlipayTransport>,
        scene: PaymentScene,
    ) -> Result<Self, PaymentError> {
        let gateway_url = if credentials.gateway_url.trim().is_empty() {
            if credentials.sandbox {
                "https://openapi-sandbox.dl.alipaydev.com/gateway.do"
            } else {
                "https://openapi.alipay.com/gateway.do"
            }
            .into()
        } else {
            credentials.gateway_url
        };
        let signer = AlipaySigner::new(&credentials.private_key, &credentials.alipay_public_keys)?;
        Ok(Self {
            signer: Arc::new(signer),
            transport,
            app_id: credentials.app_id,
            merchant_id: credentials.merchant_id,
            gateway_url,
            notify_url: credentials.notify_url,
            app_cert_sn: credentials.app_cert_sn,
            root_cert_sn: credentials.root_cert_sn,
            scene,
        })
    }

    fn validate_context(&self, context: &PaymentContext) -> Result<(), PaymentError> {
        if context.scene != self.scene {
            return Err(PaymentError::UnsupportedScene(
                context.scene.as_str().into(),
            ));
        }
        if context.application.app_id != self.app_id
            || context.merchant.merchant_id != self.merchant_id
        {
            return Err(PaymentError::MerchantMismatch(
                "Alipay client credentials do not match payment binding".into(),
            ));
        }
        Ok(())
    }

    fn signed_form(
        &self,
        method: &str,
        fields: impl IntoIterator<Item = (&'static str, String)>,
    ) -> Result<Vec<(String, String)>, PaymentError> {
        self.signed_form_with_extra(method, fields, std::iter::empty())
    }

    fn signed_form_with_extra(
        &self,
        method: &str,
        fields: impl IntoIterator<Item = (&'static str, String)>,
        extra: impl IntoIterator<Item = (&'static str, String)>,
    ) -> Result<Vec<(String, String)>, PaymentError> {
        let business: HashMap<String, String> = fields
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect();
        let mut params = BTreeMap::from([
            ("app_id".into(), self.app_id.clone()),
            ("charset".into(), "utf-8".into()),
            ("format".into(), "json".into()),
            ("method".into(), method.into()),
            ("notify_url".into(), self.notify_url.clone()),
            ("sign_type".into(), "RSA2".into()),
            ("timestamp".into(), alipay_timestamp()),
            ("version".into(), "1.0".into()),
            (
                "biz_content".into(),
                serde_json::to_string(&business)
                    .map_err(|_| PaymentError::Internal("Alipay biz encoding failed".into()))?,
            ),
        ]);
        if let Some(value) = &self.app_cert_sn {
            params.insert("app_cert_sn".into(), value.clone());
        }
        if let Some(value) = &self.root_cert_sn {
            params.insert("alipay_root_cert_sn".into(), value.clone());
        }
        for (key, value) in extra {
            params.insert(key.into(), value);
        }
        let source = sign_source(&params, true);
        let signature = self.signer.sign(&source)?;
        Ok(params
            .into_iter()
            .chain(std::iter::once(("sign".into(), signature)))
            .collect())
    }

    async fn post(
        &self,
        method: &str,
        response_key: &str,
        fields: impl IntoIterator<Item = (&'static str, String)>,
    ) -> Result<Value, PaymentError> {
        let form = self.signed_form(method, fields)?;
        let response = self
            .transport
            .send(AlipayHttpRequest {
                url: self.gateway_url.clone(),
                form,
            })
            .await?;
        if !(200..300).contains(&response.status) {
            return Err(PaymentError::ProviderUnavailable(format!(
                "Alipay HTTP {}",
                response.status
            )));
        }
        let body = String::from_utf8(response.body)
            .map_err(|_| PaymentError::ProviderRejected("Alipay response is not UTF-8".into()))?;
        let value: Value = serde_json::from_str(&body)
            .map_err(|_| PaymentError::ProviderRejected("Alipay response is malformed".into()))?;
        let response = extract_json_object(&body, response_key)?;
        let signature = value.get("sign").and_then(Value::as_str).ok_or_else(|| {
            PaymentError::SignatureInvalid("Alipay response signature missing".into())
        })?;
        if !self.signer.verify(response, signature)? {
            return Err(PaymentError::SignatureInvalid(
                "Alipay response signature invalid".into(),
            ));
        }
        Ok(value)
    }
}

impl PaymentAdapter for AlipayAdapter {
    fn scene(&self) -> PaymentScene {
        self.scene
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            create_order: true,
            query_order: true,
            verify_notification: true,
            close_order: true,
            create_refund: true,
            query_refund: true,
        }
    }

    fn create_order<'a>(
        &'a self,
        context: &'a PaymentContext,
        request: &'a PaymentOrderRequest,
    ) -> PaymentFuture<'a, PaymentOrderResult> {
        Box::pin(async move {
            self.validate_context(context)?;
            if request.currency != "CNY" {
                return Err(PaymentError::InvalidRequest(
                    "Alipay supports CNY only".into(),
                ));
            }
            let total_amount = minor_to_decimal(request.amount_minor)?;
            let timeout_express = request.timeout_minutes.map(|minutes| format!("{minutes}m"));
            let action = match self.scene {
                PaymentScene::AlipayPage => {
                    let mut fields = vec![
                        ("out_trade_no", request.out_trade_no.clone()),
                        ("total_amount", total_amount),
                        ("subject", request.description.clone()),
                        ("product_code", "FAST_INSTANT_TRADE_PAY".into()),
                        ("qr_pay_mode", "4".into()),
                        ("qrcode_width", "120".into()),
                    ];
                    if let Some(timeout) = timeout_express.clone() {
                        fields.push(("timeout_express", timeout));
                    }
                    let extra = request
                        .return_url
                        .clone()
                        .map(|url| vec![("return_url", url)])
                        .unwrap_or_default();
                    let form =
                        self.signed_form_with_extra("alipay.trade.page.pay", fields, extra)?;
                    PaymentAction::RedirectUrl {
                        url: append_query(&self.gateway_url, &form)?,
                    }
                }
                PaymentScene::AlipayWap => {
                    let mut fields = vec![
                        ("out_trade_no", request.out_trade_no.clone()),
                        ("total_amount", total_amount),
                        ("subject", request.description.clone()),
                        ("product_code", "QUICK_WAP_WAY".into()),
                    ];
                    if let Some(timeout) = timeout_express.clone() {
                        fields.push(("timeout_express", timeout));
                    }
                    let extra = request
                        .return_url
                        .clone()
                        .map(|url| vec![("return_url", url)])
                        .unwrap_or_default();
                    let form =
                        self.signed_form_with_extra("alipay.trade.wap.pay", fields, extra)?;
                    PaymentAction::RedirectUrl {
                        url: append_query(&self.gateway_url, &form)?,
                    }
                }
                PaymentScene::AlipayApp => {
                    let mut fields = vec![
                        ("out_trade_no", request.out_trade_no.clone()),
                        ("total_amount", total_amount),
                        ("subject", request.description.clone()),
                        ("product_code", "QUICK_MSECURITY_PAY".into()),
                    ];
                    if let Some(timeout) = timeout_express.clone() {
                        fields.push(("timeout_express", timeout));
                    }
                    let form = self.signed_form("alipay.trade.app.pay", fields)?;
                    PaymentAction::AppOrder {
                        // The Alipay APP SDK expects the signed order string, not a
                        // gateway URL. Prefixing the gateway makes the client SDK
                        // treat the URL as a parameter and fail to parse the order.
                        order: serde_urlencoded::to_string(&form).map_err(|_| {
                            PaymentError::Internal("Alipay order encoding failed".into())
                        })?,
                    }
                }
                PaymentScene::AlipayMiniProgram => {
                    let mut fields = vec![
                        ("out_trade_no", request.out_trade_no.clone()),
                        ("total_amount", total_amount),
                        ("subject", request.description.clone()),
                    ];
                    if let Some(timeout) = timeout_express {
                        fields.push(("timeout_express", timeout));
                    }
                    let value = self
                        .post(
                            "alipay.trade.create",
                            "alipay_trade_create_response",
                            fields,
                        )
                        .await?;
                    let response = response_node(&value, "alipay_trade_create_response")?;
                    require_alipay_success(response)?;
                    let trade_no = response
                        .get("trade_no")
                        .and_then(Value::as_str)
                        .filter(|value| !value.is_empty())
                        .ok_or_else(|| {
                            PaymentError::ProviderRejected(
                                "Alipay trade create missing trade_no".into(),
                            )
                        })?;
                    PaymentAction::MiniProgramTradeNo {
                        trade_no: trade_no.into(),
                    }
                }
                scene => {
                    return Err(PaymentError::UnsupportedScene(scene.as_str().into()));
                }
            };
            Ok(PaymentOrderResult {
                provider_trade_no: None,
                amount_minor: request.amount_minor,
                currency: request.currency.clone(),
                action,
            })
        })
    }

    fn query_order<'a>(
        &'a self,
        context: &'a PaymentContext,
        request: &'a PaymentQuery,
    ) -> PaymentFuture<'a, PaymentQueryResult> {
        Box::pin(async move {
            self.validate_context(context)?;
            let out_trade_no = request
                .out_trade_no
                .as_deref()
                .ok_or_else(|| PaymentError::InvalidRequest("out_trade_no required".into()))?;
            let value = self
                .post(
                    "alipay.trade.query",
                    "alipay_trade_query_response",
                    [("out_trade_no", out_trade_no.to_string())],
                )
                .await?;
            let response = response_node(&value, "alipay_trade_query_response")?;
            require_alipay_success(response)?;
            let trade_status = response
                .get("trade_status")
                .and_then(Value::as_str)
                .unwrap_or("UNKNOWN");
            let status = match trade_status {
                "TRADE_SUCCESS" | "TRADE_FINISHED" => PaymentStatus::Paid,
                "TRADE_CLOSED" => PaymentStatus::Closed,
                "WAIT_BUYER_PAY" => PaymentStatus::Pending,
                _ => PaymentStatus::Unknown,
            };
            Ok(PaymentQueryResult {
                provider_trade_no: response
                    .get("trade_no")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                amount_minor: response
                    .get("total_amount")
                    .and_then(Value::as_str)
                    .map(decimal_to_minor)
                    .transpose()?,
                currency: Some("CNY".into()),
                status,
                trade_state: trade_status.into(),
            })
        })
    }

    fn close_order<'a>(
        &'a self,
        context: &'a PaymentContext,
        request: &'a PaymentClose,
    ) -> PaymentFuture<'a, ()> {
        Box::pin(async move {
            self.validate_context(context)?;
            let value = self
                .post(
                    "alipay.trade.close",
                    "alipay_trade_close_response",
                    [("out_trade_no", request.out_trade_no.clone())],
                )
                .await?;
            require_alipay_success(response_node(&value, "alipay_trade_close_response")?)
        })
    }

    fn create_refund<'a>(
        &'a self,
        context: &'a PaymentContext,
        request: &'a RefundRequest,
    ) -> PaymentFuture<'a, RefundResult> {
        Box::pin(async move {
            self.validate_context(context)?;
            if request.currency != "CNY" {
                return Err(PaymentError::InvalidRequest(
                    "Alipay supports CNY only".into(),
                ));
            }
            let mut fields = vec![
                ("out_trade_no", request.out_trade_no.clone()),
                ("refund_amount", minor_to_decimal(request.amount_minor)?),
                ("out_request_no", request.out_refund_no.clone()),
            ];
            if let Some(reason) = &request.reason {
                fields.push(("refund_reason", reason.clone()));
            }
            let value = self
                .post(
                    "alipay.trade.refund",
                    "alipay_trade_refund_response",
                    fields,
                )
                .await?;
            let response = response_node(&value, "alipay_trade_refund_response")?;
            require_alipay_success(response)?;
            Ok(RefundResult {
                provider_refund_id: response
                    .get("trade_no")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                status: PaymentRefundStatus::Succeeded,
                amount_minor: request.amount_minor,
                currency: request.currency.clone(),
            })
        })
    }

    fn query_refund<'a>(
        &'a self,
        context: &'a PaymentContext,
        request: &'a RefundQuery,
    ) -> PaymentFuture<'a, RefundResult> {
        Box::pin(async move {
            self.validate_context(context)?;
            let value = self
                .post(
                    "alipay.trade.fastpay.refund.query",
                    "alipay_trade_fastpay_refund_query_response",
                    [("out_request_no", request.out_refund_no.clone())],
                )
                .await?;
            let response = response_node(&value, "alipay_trade_fastpay_refund_query_response")?;
            require_alipay_success(response)?;
            let status = match response
                .get("refund_status")
                .and_then(Value::as_str)
                .unwrap_or("UNKNOWN")
            {
                "REFUND_SUCCESS" => PaymentRefundStatus::Succeeded,
                "REFUND_PROCESSING" => PaymentRefundStatus::Pending,
                "REFUND_CLOSED" => PaymentRefundStatus::Closed,
                "REFUND_FAILED" => PaymentRefundStatus::Failed,
                _ => PaymentRefundStatus::Unknown,
            };
            let amount_minor = response
                .get("refund_amount")
                .and_then(Value::as_str)
                .map(decimal_to_minor)
                .transpose()?
                .unwrap_or_default();
            Ok(RefundResult {
                provider_refund_id: response
                    .get("trade_no")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                status,
                amount_minor,
                currency: "CNY".into(),
            })
        })
    }
}

impl PaymentNotificationVerifier for AlipayAdapter {
    fn provider(&self) -> forge_module_integrations_api::ProviderKey {
        forge_module_integrations_api::ProviderKey::alipay()
    }

    fn verify_notification<'a>(
        &'a self,
        context: &'a forge_module_payment_api::NotificationContext,
        raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedNotification> {
        Box::pin(async move {
            if context.provider != self.provider() {
                return Err(PaymentError::ProviderRejected(
                    "notification provider does not match adapter".into(),
                ));
            }
            let params = parse_form_params(&raw.body);
            let signature = params
                .get("sign")
                .cloned()
                .ok_or_else(|| PaymentError::SignatureInvalid("Alipay sign missing".into()))?;
            let source = sign_source(&params, false);
            if !self.signer.verify(&source, &signature)? {
                return Err(PaymentError::SignatureInvalid(
                    "Alipay notification signature invalid".into(),
                ));
            }
            let app_id = params
                .get("app_id")
                .ok_or_else(|| PaymentError::ProviderRejected("Alipay app_id missing".into()))?;
            let seller_id = params
                .get("seller_id")
                .ok_or_else(|| PaymentError::ProviderRejected("Alipay seller_id missing".into()))?;
            if app_id != &self.app_id || seller_id != &self.merchant_id {
                return Err(PaymentError::MerchantMismatch(
                    "Alipay notification merchant mismatch".into(),
                ));
            }
            let trade_status = params
                .get("trade_status")
                .ok_or_else(|| {
                    PaymentError::ProviderRejected("Alipay trade_status missing".into())
                })?
                .clone();
            let out_trade_no = params.get("out_trade_no").cloned().ok_or_else(|| {
                PaymentError::ProviderRejected("Alipay out_trade_no missing".into())
            })?;
            let provider_trade_no = params
                .get("trade_no")
                .cloned()
                .ok_or_else(|| PaymentError::ProviderRejected("Alipay trade_no missing".into()))?;
            let amount_minor = decimal_to_minor(params.get("total_amount").ok_or_else(|| {
                PaymentError::ProviderRejected("Alipay total_amount missing".into())
            })?)?;
            Ok(VerifiedNotification {
                provider_event_id: params
                    .get("notify_id")
                    .cloned()
                    .unwrap_or_else(|| provider_trade_no.clone()),
                provider_trade_no,
                out_trade_no,
                merchant_id: seller_id.clone(),
                app_id: app_id.clone(),
                seller_id: Some(seller_id.clone()),
                amount_minor,
                currency: "CNY".into(),
                succeeded: matches!(trade_status.as_str(), "TRADE_SUCCESS" | "TRADE_FINISHED"),
                trade_state: trade_status,
            })
        })
    }
}

fn parse_form_params(body: &[u8]) -> BTreeMap<String, String> {
    url::form_urlencoded::parse(body)
        .into_owned()
        .collect::<BTreeMap<_, _>>()
}

fn sign_source(params: &BTreeMap<String, String>, include_sign_type: bool) -> String {
    params
        .iter()
        .filter(|(key, value)| {
            key.as_str() != "sign"
                && (include_sign_type || key.as_str() != "sign_type")
                && !value.is_empty()
        })
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("&")
}

fn extract_json_object<'a>(body: &'a str, key: &str) -> Result<&'a str, PaymentError> {
    let marker = format!("\"{key}\"");
    let key_at = body.find(&marker).ok_or_else(|| {
        PaymentError::ProviderRejected(format!("Alipay response missing `{key}`"))
    })?;
    let after_key = &body[key_at + marker.len()..];
    let colon = after_key.find(':').ok_or_else(|| {
        PaymentError::ProviderRejected("Alipay response JSON is malformed".into())
    })?;
    let after_colon = &after_key[colon + 1..];
    let start = after_colon
        .find('{')
        .ok_or_else(|| PaymentError::ProviderRejected("Alipay response node missing".into()))?
        + key_at
        + marker.len()
        + colon
        + 1;
    let bytes = body.as_bytes();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for index in start..bytes.len() {
        let byte = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Ok(&body[start..=index]);
                }
            }
            _ => {}
        }
    }
    Err(PaymentError::ProviderRejected(
        "Alipay response JSON is truncated".into(),
    ))
}

fn response_node<'a>(value: &'a Value, key: &str) -> Result<&'a Value, PaymentError> {
    value
        .get(key)
        .ok_or_else(|| PaymentError::ProviderRejected(format!("Alipay missing `{key}`")))
}

fn require_alipay_success(response: &Value) -> Result<(), PaymentError> {
    let code = response
        .get("code")
        .and_then(Value::as_str)
        .unwrap_or("UNKNOWN");
    if code == "10000" {
        return Ok(());
    }
    let sub_code = response.get("sub_code").and_then(Value::as_str);
    if sub_code == Some("ACQ.TRADE_NOT_EXIST") {
        return Err(PaymentError::OrderNotFound(
            sub_code.unwrap_or("ACQ.TRADE_NOT_EXIST").into(),
        ));
    }
    Err(PaymentError::ProviderRejected(code.into()))
}

fn append_query(base: &str, form: &[(String, String)]) -> Result<String, PaymentError> {
    let query = serde_urlencoded::to_string(form)
        .map_err(|_| PaymentError::Internal("Alipay form encoding failed".into()))?;
    let separator = if base.contains('?') { '&' } else { '?' };
    Ok(format!("{base}{separator}{query}"))
}

fn minor_to_decimal(amount_minor: i64) -> Result<String, PaymentError> {
    if amount_minor <= 0 {
        return Err(PaymentError::InvalidRequest(
            "payment amount must be positive".into(),
        ));
    }
    Ok(format!("{}.{:02}", amount_minor / 100, amount_minor % 100))
}

fn decimal_to_minor(value: &str) -> Result<i64, PaymentError> {
    let (major, minor) = value.split_once('.').unwrap_or((value, ""));
    if minor.len() > 2 || !major.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(PaymentError::ProviderRejected(
            "Alipay amount is malformed".into(),
        ));
    }
    if !minor.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(PaymentError::ProviderRejected(
            "Alipay amount is malformed".into(),
        ));
    }
    let major = major
        .parse::<i64>()
        .map_err(|_| PaymentError::ProviderRejected("Alipay amount overflow".into()))?;
    let minor = match minor.len() {
        0 => 0,
        1 => minor.parse::<i64>().unwrap_or(0) * 10,
        2 => minor.parse::<i64>().unwrap_or(0),
        _ => unreachable!(),
    };
    major
        .checked_mul(100)
        .and_then(|value| value.checked_add(minor))
        .ok_or_else(|| PaymentError::ProviderRejected("Alipay amount overflow".into()))
}

fn alipay_timestamp() -> String {
    let timestamp = time::OffsetDateTime::now_utc()
        .to_offset(time::UtcOffset::from_hms(8, 0, 0).expect("fixed UTC+8 offset"));
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        timestamp.year(),
        u8::from(timestamp.month()),
        timestamp.day(),
        timestamp.hour(),
        timestamp.minute(),
        timestamp.second()
    )
}

impl AlipaySigner {
    fn new(private_key: &str, public_keys: &[String]) -> Result<Self, PaymentError> {
        use rsa::pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey};
        use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey};

        let private_bytes = decode_key_material(private_key);
        let private = if private_key.contains("-----BEGIN ") {
            rsa::RsaPrivateKey::from_pkcs8_pem(private_key)
                .or_else(|_| rsa::RsaPrivateKey::from_pkcs1_pem(private_key))
        } else {
            rsa::RsaPrivateKey::from_pkcs8_der(&private_bytes)
                .or_else(|_| rsa::RsaPrivateKey::from_pkcs1_der(&private_bytes))
        }
        .map_err(|_| PaymentError::PaymentConfigInvalid("Alipay private key is invalid".into()))?;

        if public_keys.is_empty() {
            return Err(PaymentError::PaymentConfigInvalid(
                "Alipay requires at least one verification public key".into(),
            ));
        }
        let mut parsed_public_keys = Vec::with_capacity(public_keys.len());
        for public_key in public_keys {
            let public_bytes = decode_key_material(public_key);
            let public = if public_key.contains("-----BEGIN ") {
                rsa::RsaPublicKey::from_public_key_pem(public_key)
                    .or_else(|_| rsa::RsaPublicKey::from_pkcs1_pem(public_key))
            } else {
                rsa::RsaPublicKey::from_public_key_der(&public_bytes)
                    .or_else(|_| rsa::RsaPublicKey::from_pkcs1_der(&public_bytes))
            }
            .map_err(|_| {
                PaymentError::PaymentConfigInvalid("Alipay public key is invalid".into())
            })?;
            parsed_public_keys.push(public);
        }
        Ok(Self {
            private_key: private,
            public_keys: parsed_public_keys,
        })
    }

    fn sign(&self, source: &str) -> Result<String, PaymentError> {
        let digest = Sha256::digest(source.as_bytes());
        let signature = self
            .private_key
            .sign(rsa::Pkcs1v15Sign::new::<Sha256>(), &digest)
            .map_err(|_| PaymentError::Internal("Alipay request signing failed".into()))?;
        Ok(base64::engine::general_purpose::STANDARD.encode(signature))
    }

    fn verify(&self, source: &str, signature: &str) -> Result<bool, PaymentError> {
        let signature = base64::engine::general_purpose::STANDARD
            .decode(signature)
            .map_err(|_| PaymentError::SignatureInvalid("Alipay signature is not base64".into()))?;
        let digest = Sha256::digest(source.as_bytes());
        Ok(self.public_keys.iter().any(|key| {
            key.verify(rsa::Pkcs1v15Sign::new::<Sha256>(), &digest, &signature)
                .is_ok()
        }))
    }
}

fn decode_key_material(raw: &str) -> Vec<u8> {
    let compact: String = raw
        .lines()
        .filter(|line| !line.contains("-----BEGIN") && !line.contains("-----END"))
        .collect();
    base64::engine::general_purpose::STANDARD
        .decode(compact.as_bytes())
        .unwrap_or_else(|_| raw.as_bytes().to_vec())
}
