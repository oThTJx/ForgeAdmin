//! WeChat Pay API v3 adapter built on the reviewed `wxpay-rs` SDK.
//!
//! Provider payloads and SDK types remain private to this crate. Callers see
//! only the normalized payment contracts.

use forge_module_payment_api::{
    AdapterCapabilities, NotificationContext, PaymentAction, PaymentAdapter, PaymentContext,
    PaymentError, PaymentFuture, PaymentNotificationVerifier, PaymentOrderRequest,
    PaymentOrderResult, PaymentQuery, PaymentQueryResult, PaymentRefundNotificationVerifier,
    PaymentRefundStatus, PaymentScene, PaymentStatus, RawNotification, RefundQuery, RefundRequest,
    RefundResult, VerifiedNotification, VerifiedRefundNotification,
};
use std::sync::Arc;
use wxpay_rs::notify::NotifyHeaders;
use wxpay_rs::services::payments::app::AppRequest;
use wxpay_rs::services::payments::h5::{H5Info, H5Request, SceneInfo};
use wxpay_rs::services::payments::jsapi::Amount;
use wxpay_rs::services::payments::jsapi::{JsapiRequest, Payer};
use wxpay_rs::services::payments::native::NativeRequest;
use wxpay_rs::services::payments::PaymentOptions;
use wxpay_rs::services::refund::{
    RefundAmount as WxRefundAmount, RefundRequest as WxRefundRequest,
};
use wxpay_rs::{WxPayClient, WxPayConfig, WxPayError};

#[derive(Clone)]
pub struct WechatCredentials {
    pub app_id: String,
    pub merchant_id: String,
    pub api_v3_key: String,
    pub private_key_pem: Vec<u8>,
    pub cert_serial: String,
    pub notify_url: String,
    pub refund_notify_url: String,
    pub platform_certificates: Vec<Vec<u8>>,
    pub platform_public_keys: Vec<(String, Vec<u8>)>,
}

impl std::fmt::Debug for WechatCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WechatCredentials")
            .field("app_id", &self.app_id)
            .field("merchant_id", &self.merchant_id)
            .field("api_v3_key", &"[REDACTED]")
            .field("private_key_pem", &"[REDACTED]")
            .field("cert_serial", &self.cert_serial)
            .field("notify_url", &self.notify_url)
            .field("refund_notify_url", &self.refund_notify_url)
            .field("platform_certificates", &self.platform_certificates.len())
            .field("platform_public_keys", &self.platform_public_keys.len())
            .finish()
    }
}

pub struct WechatNativeAdapter {
    client: Arc<WxPayClient>,
    notify_url: String,
    refund_notify_url: String,
    scene: PaymentScene,
}

impl WechatNativeAdapter {
    pub async fn new(credentials: WechatCredentials) -> Result<Self, PaymentError> {
        Self::new_for_scene(credentials, PaymentScene::WechatNative).await
    }

    pub async fn new_for_scene(
        credentials: WechatCredentials,
        scene: PaymentScene,
    ) -> Result<Self, PaymentError> {
        let client = Self::build_client(&credentials).await?;
        Ok(Self {
            client,
            notify_url: credentials.notify_url,
            refund_notify_url: credentials.refund_notify_url,
            scene,
        })
    }

    pub async fn build_client(
        credentials: &WechatCredentials,
    ) -> Result<Arc<WxPayClient>, PaymentError> {
        let mut builder = WxPayConfig::builder()
            .app_id(credentials.app_id.clone())
            .merchant_id(credentials.merchant_id.clone())
            .api_v3_key(credentials.api_v3_key.clone())
            .private_key(credentials.private_key_pem.clone())
            .cert_serial_number(credentials.cert_serial.clone());
        for certificate in &credentials.platform_certificates {
            let certificate = certificate.clone();
            builder = builder.platform_certificate(certificate);
        }
        for (key_id, pem) in &credentials.platform_public_keys {
            builder = builder.platform_public_key(key_id.clone(), pem.clone());
        }
        let config = builder.build().map_err(map_sdk_error)?;
        let client = WxPayClient::new(config).await.map_err(map_sdk_error)?;
        Ok(Arc::new(client))
    }

    pub fn from_client(
        client: Arc<WxPayClient>,
        notify_url: impl Into<String>,
        refund_notify_url: impl Into<String>,
    ) -> Self {
        Self::from_client_for_scene(
            client,
            notify_url,
            refund_notify_url,
            PaymentScene::WechatNative,
        )
    }

    pub fn from_client_for_scene(
        client: Arc<WxPayClient>,
        notify_url: impl Into<String>,
        refund_notify_url: impl Into<String>,
        scene: PaymentScene,
    ) -> Self {
        Self {
            client,
            notify_url: notify_url.into(),
            refund_notify_url: refund_notify_url.into(),
            scene,
        }
    }

    fn validate_context(&self, context: &PaymentContext) -> Result<(), PaymentError> {
        if context.scene != self.scene {
            return Err(PaymentError::UnsupportedScene(
                context.scene.as_str().into(),
            ));
        }
        let config = self.client.config();
        if config.app_id != context.application.app_id
            || config.merchant_id != context.merchant.merchant_id
        {
            return Err(PaymentError::MerchantMismatch(
                "client credentials do not match payment binding".into(),
            ));
        }
        Ok(())
    }

    fn payment_options(request: &PaymentOrderRequest) -> Result<PaymentOptions, PaymentError> {
        let time_expire = match request.expires_at_unix {
            Some(expires) => {
                let instant =
                    time::OffsetDateTime::from_unix_timestamp(expires as i64).map_err(|_| {
                        PaymentError::InvalidRequest("expires_at_unix is out of range".into())
                    })?;
                Some(
                    instant
                        .format(&time::format_description::well_known::Rfc3339)
                        .map_err(|_| {
                            PaymentError::InvalidRequest("expires_at_unix is out of range".into())
                        })?,
                )
            }
            None => None,
        };
        Ok(PaymentOptions {
            time_expire,
            ..Default::default()
        })
    }
}

impl PaymentAdapter for WechatNativeAdapter {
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
                    "WeChat Pay supports CNY only".into(),
                ));
            }
            if !valid_merchant_no(&request.out_trade_no, 6, 32) {
                return Err(PaymentError::InvalidRequest(
                    "WeChat out_trade_no must be 6-32 characters of [0-9A-Za-z_-|*]".into(),
                ));
            }
            let amount = Some(Amount {
                total: u64::try_from(request.amount_minor).map_err(|_| {
                    PaymentError::InvalidRequest("payment amount must be a positive integer".into())
                })?,
                currency: Some(request.currency.clone()),
            });
            let options = Self::payment_options(request)?;
            let action = match self.scene {
                PaymentScene::WechatNative => {
                    let response = self
                        .client
                        .native()
                        .create_order_with_options(
                            &NativeRequest {
                                appid: context.application.app_id.clone(),
                                mchid: context.merchant.merchant_id.clone(),
                                description: request.description.clone(),
                                out_trade_no: request.out_trade_no.clone(),
                                amount,
                                notify_url: Some(self.notify_url.clone()),
                            },
                            &options,
                        )
                        .await
                        .map_err(map_sdk_error)?;
                    PaymentAction::QrCodeUrl {
                        url: response.code_url,
                    }
                }
                PaymentScene::WechatH5 => {
                    let ip = request.client_context.client_ip.clone().ok_or_else(|| {
                        PaymentError::InvalidRequest(
                            "WeChat H5 payment requires a trusted client IP".into(),
                        )
                    })?;
                    let response = self
                        .client
                        .h5()
                        .create_order_with_options(
                            &H5Request {
                                appid: context.application.app_id.clone(),
                                mchid: context.merchant.merchant_id.clone(),
                                description: request.description.clone(),
                                out_trade_no: request.out_trade_no.clone(),
                                amount,
                                notify_url: Some(self.notify_url.clone()),
                                scene_info: Some(SceneInfo {
                                    payer_client_ip: Some(ip),
                                    device_id: None,
                                    h5_info: Some(H5Info {
                                        r#type: "Wap".into(),
                                    }),
                                }),
                            },
                            &options,
                        )
                        .await
                        .map_err(map_sdk_error)?;
                    PaymentAction::RedirectUrl {
                        url: append_redirect_url(response.h5_url, request.return_url.as_deref())?,
                    }
                }
                PaymentScene::WechatApp => {
                    let response = self
                        .client
                        .app()
                        .create_order_with_options(
                            &AppRequest {
                                appid: context.application.app_id.clone(),
                                mchid: context.merchant.merchant_id.clone(),
                                description: request.description.clone(),
                                out_trade_no: request.out_trade_no.clone(),
                                amount,
                                notify_url: Some(self.notify_url.clone()),
                            },
                            &options,
                        )
                        .await
                        .map_err(map_sdk_error)?;
                    let params = self
                        .client
                        .app()
                        .generate_pay_params_for_app(
                            &context.application.app_id,
                            &response.prepay_id,
                        )
                        .await
                        .map_err(map_sdk_error)?;
                    PaymentAction::App {
                        params: forge_module_payment_api::AppParams {
                            app_id: params.appid,
                            partner_id: params.partnerid,
                            prepay_id: params.prepayid,
                            package: params.package,
                            nonce_str: params.noncestr,
                            time_stamp: params.timestamp,
                            sign: params.sign,
                        },
                    }
                }
                PaymentScene::WechatJsapi | PaymentScene::WechatMiniProgram => {
                    let openid = request.payer_id.clone().ok_or_else(|| {
                        PaymentError::InvalidRequest(
                            "WeChat JSAPI payment requires a linked OpenID".into(),
                        )
                    })?;
                    let response = self
                        .client
                        .jsapi()
                        .create_order_with_options(
                            &JsapiRequest {
                                appid: context.application.app_id.clone(),
                                mchid: context.merchant.merchant_id.clone(),
                                description: request.description.clone(),
                                out_trade_no: request.out_trade_no.clone(),
                                amount,
                                payer: Some(Payer { openid }),
                                notify_url: Some(self.notify_url.clone()),
                            },
                            &options,
                        )
                        .await
                        .map_err(map_sdk_error)?;
                    let params = self
                        .client
                        .jsapi()
                        .generate_pay_params_for_app(
                            &context.application.app_id,
                            &response.prepay_id,
                        )
                        .await
                        .map_err(map_sdk_error)?;
                    PaymentAction::Jsapi {
                        params: forge_module_payment_api::JsapiParams {
                            app_id: params.appid,
                            time_stamp: params.timestamp,
                            nonce_str: params.nonce_str,
                            package: params.package,
                            sign_type: params.sign_type,
                            pay_sign: params.pay_sign,
                        },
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
            let transaction = self
                .client
                .query()
                .by_out_trade_no(out_trade_no)
                .await
                .map_err(map_sdk_error)?;
            if transaction.appid != context.application.app_id
                || transaction.mchid != context.merchant.merchant_id
            {
                return Err(PaymentError::MerchantMismatch(
                    "provider query returned the wrong application or merchant".into(),
                ));
            }
            let status = match transaction.trade_state.as_str() {
                "SUCCESS" => PaymentStatus::Paid,
                // REFUND means the payment succeeded and was later refunded; the
                // attempt itself was still paid.
                "REFUND" => PaymentStatus::Paid,
                "CLOSED" | "REVOKED" => PaymentStatus::Closed,
                "NOTPAY" | "USERPAYING" => PaymentStatus::Pending,
                // PAYERROR is a definitive failure, not a pending payment.
                "PAYERROR" => PaymentStatus::Failed,
                _ => PaymentStatus::Unknown,
            };
            Ok(PaymentQueryResult {
                provider_trade_no: transaction.transaction_id,
                amount_minor: transaction
                    .amount
                    .as_ref()
                    .map(|amount| i64::try_from(amount.total))
                    .transpose()
                    .map_err(|_| PaymentError::ProviderRejected("amount overflow".into()))?,
                currency: transaction
                    .amount
                    .as_ref()
                    .and_then(|amount| amount.currency.clone()),
                status,
                trade_state: transaction.trade_state,
            })
        })
    }

    fn close_order<'a>(
        &'a self,
        context: &'a PaymentContext,
        request: &'a forge_module_payment_api::PaymentClose,
    ) -> PaymentFuture<'a, ()> {
        Box::pin(async move {
            self.validate_context(context)?;
            self.client
                .query()
                .close(&request.out_trade_no)
                .await
                .map_err(map_sdk_error)?;
            Ok(())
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
                    "WeChat Pay supports CNY only".into(),
                ));
            }
            if !valid_merchant_no(&request.out_trade_no, 6, 32) {
                return Err(PaymentError::InvalidRequest(
                    "WeChat out_trade_no must be 6-32 characters of [0-9A-Za-z_-|*]".into(),
                ));
            }
            if !valid_merchant_no(&request.out_refund_no, 6, 64) {
                return Err(PaymentError::InvalidRequest(
                    "WeChat out_refund_no must be 6-64 characters of [0-9A-Za-z_-|*]".into(),
                ));
            }
            let response = self
                .client
                .refund()
                .create_refund(&WxRefundRequest {
                    transaction_id: None,
                    out_trade_no: Some(request.out_trade_no.clone()),
                    out_refund_no: request.out_refund_no.clone(),
                    reason: request.reason.clone(),
                    amount: WxRefundAmount {
                        refund: u64::try_from(request.amount_minor).map_err(|_| {
                            PaymentError::InvalidRequest("refund amount is invalid".into())
                        })?,
                        total: u64::try_from(request.original_amount_minor).map_err(|_| {
                            PaymentError::InvalidRequest(
                                "original payment amount is invalid".into(),
                            )
                        })?,
                        currency: request.currency.clone(),
                    },
                    notify_url: Some(self.refund_notify_url.clone()),
                })
                .await
                .map_err(map_sdk_error)?;
            Ok(refund_result(
                response,
                request.amount_minor,
                &request.currency,
            ))
        })
    }

    fn query_refund<'a>(
        &'a self,
        context: &'a PaymentContext,
        request: &'a RefundQuery,
    ) -> PaymentFuture<'a, RefundResult> {
        Box::pin(async move {
            self.validate_context(context)?;
            let response = self
                .client
                .refund()
                .query_refund(&request.out_refund_no)
                .await
                .map_err(map_sdk_error)?;
            let amount_minor = response
                .amount
                .as_ref()
                .map(|amount| i64::try_from(amount.refund))
                .transpose()
                .map_err(|_| PaymentError::ProviderRejected("refund amount overflow".into()))?;
            let currency = response
                .amount
                .as_ref()
                .map(|amount| amount.currency.clone())
                .unwrap_or_else(|| "CNY".into());
            Ok(refund_result(
                response,
                amount_minor.unwrap_or_default(),
                &currency,
            ))
        })
    }
}

fn refund_result(
    response: wxpay_rs::services::refund::RefundResponse,
    amount_minor: i64,
    currency: &str,
) -> RefundResult {
    RefundResult {
        provider_refund_id: (!response.refund_id.is_empty()).then_some(response.refund_id),
        status: match response.status.as_str() {
            "SUCCESS" => PaymentRefundStatus::Succeeded,
            "PROCESSING" => PaymentRefundStatus::Pending,
            "CLOSED" => PaymentRefundStatus::Closed,
            "ABNORMAL" => PaymentRefundStatus::Failed,
            _ => PaymentRefundStatus::Unknown,
        },
        amount_minor,
        currency: currency.into(),
    }
}

impl PaymentNotificationVerifier for WechatNativeAdapter {
    fn provider(&self) -> forge_module_integrations_api::ProviderKey {
        forge_module_integrations_api::ProviderKey::wechat()
    }

    fn verify_notification<'a>(
        &'a self,
        context: &'a NotificationContext,
        raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedNotification> {
        Box::pin(async move {
            if context.provider != forge_module_integrations_api::ProviderKey::wechat() {
                return Err(PaymentError::ProviderRejected(
                    "notification provider does not match adapter".into(),
                ));
            }
            let handler = self
                .client
                .notify_handler()
                .map_err(map_notification_error)?;
            let verified = handler
                .verify_and_parse(
                    NotifyHeaders {
                        timestamp: unique_header(&raw.headers, "wechatpay-timestamp")?,
                        nonce: unique_header(&raw.headers, "wechatpay-nonce")?,
                        serial: unique_header(&raw.headers, "wechatpay-serial")?,
                        signature: unique_header(&raw.headers, "wechatpay-signature")?,
                    },
                    &raw.body,
                )
                .await
                .map_err(map_notification_error)?;
            let payment = handler
                .handle_verified_payment_notify(&verified)
                .await
                .map_err(map_notification_error)?;
            if payment.appid != context.application.app_id
                || payment.mchid != context.merchant.merchant_id
            {
                return Err(PaymentError::MerchantMismatch(
                    "notification merchant or application mismatch".into(),
                ));
            }
            let amount = payment.amount.as_ref().ok_or_else(|| {
                PaymentError::ProviderRejected("WeChat notification missing amount".into())
            })?;
            let amount_minor = i64::try_from(amount.total).map_err(|_| {
                PaymentError::ProviderRejected("WeChat notification amount overflow".into())
            })?;
            let succeeded = notification_succeeded(&payment.trade_state);
            Ok(VerifiedNotification {
                provider_event_id: verified.request().id.clone(),
                provider_trade_no: payment.transaction_id,
                out_trade_no: payment.out_trade_no,
                merchant_id: payment.mchid,
                app_id: payment.appid,
                seller_id: None,
                amount_minor,
                currency: amount.currency.clone(),
                trade_state: payment.trade_state,
                succeeded,
            })
        })
    }
}

impl PaymentRefundNotificationVerifier for WechatNativeAdapter {
    fn provider(&self) -> forge_module_integrations_api::ProviderKey {
        forge_module_integrations_api::ProviderKey::wechat()
    }

    fn verify_refund_notification<'a>(
        &'a self,
        context: &'a NotificationContext,
        raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedRefundNotification> {
        Box::pin(async move {
            if context.provider != forge_module_integrations_api::ProviderKey::wechat() {
                return Err(PaymentError::ProviderRejected(
                    "notification provider does not match adapter".into(),
                ));
            }
            let handler = self
                .client
                .notify_handler()
                .map_err(map_notification_error)?;
            let verified = handler
                .verify_and_parse(
                    NotifyHeaders {
                        timestamp: unique_header(&raw.headers, "wechatpay-timestamp")?,
                        nonce: unique_header(&raw.headers, "wechatpay-nonce")?,
                        serial: unique_header(&raw.headers, "wechatpay-serial")?,
                        signature: unique_header(&raw.headers, "wechatpay-signature")?,
                    },
                    &raw.body,
                )
                .await
                .map_err(map_notification_error)?;
            let refund = handler
                .handle_verified_refund_notify(&verified)
                .await
                .map_err(map_notification_error)?;
            let amount = refund.amount.as_ref().ok_or_else(|| {
                PaymentError::ProviderRejected("WeChat refund notification missing amount".into())
            })?;
            if amount.refund > amount.total {
                return Err(PaymentError::ProviderRejected(
                    "WeChat refund amount exceeds order total".into(),
                ));
            }
            let amount_minor = i64::try_from(amount.refund).map_err(|_| {
                PaymentError::ProviderRejected("WeChat refund amount overflow".into())
            })?;
            let total_amount_minor = i64::try_from(amount.total).map_err(|_| {
                PaymentError::ProviderRejected("WeChat refund total amount overflow".into())
            })?;
            Ok(VerifiedRefundNotification {
                provider_event_id: verified.request().id.clone(),
                provider_refund_id: refund.refund_id,
                out_refund_no: refund.out_refund_no,
                out_trade_no: refund.out_trade_no,
                merchant_id: refund.mchid,
                amount_minor,
                total_amount_minor,
                currency: "CNY".into(),
                refund_status: refund.refund_status,
            })
        })
    }
}

fn notification_succeeded(trade_state: &str) -> bool {
    trade_state == "SUCCESS"
}

fn valid_merchant_no(value: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'|' | b'*'))
}

fn append_redirect_url(h5_url: String, redirect_url: Option<&str>) -> Result<String, PaymentError> {
    let Some(redirect_url) = redirect_url else {
        return Ok(h5_url);
    };
    let mut parsed = url::Url::parse(&h5_url)
        .map_err(|_| PaymentError::ProviderRejected("WeChat H5 URL is malformed".into()))?;
    parsed
        .query_pairs_mut()
        .append_pair("redirect_url", redirect_url);
    Ok(parsed.to_string())
}

fn unique_header<'a>(headers: &'a [(String, String)], name: &str) -> Result<&'a str, PaymentError> {
    let mut matches = headers
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name));
    let (_, value) = matches
        .next()
        .ok_or_else(|| PaymentError::SignatureInvalid(format!("missing WeChat header `{name}`")))?;
    if matches.next().is_some()
        || value.is_empty()
        || value.bytes().any(|byte| byte.is_ascii_control())
    {
        return Err(PaymentError::SignatureInvalid(format!(
            "invalid or duplicate WeChat header `{name}`"
        )));
    }
    Ok(value)
}

fn map_notification_error(error: WxPayError) -> PaymentError {
    match error {
        WxPayError::CertificateNotFound(_) => {
            PaymentError::SignatureInvalid("unknown WeChat platform key".into())
        }
        WxPayError::NotifySignatureVerificationFailed
        | WxPayError::SignatureVerificationFailed
        | WxPayError::InvalidSignatureFormat(_) => {
            PaymentError::SignatureInvalid("WeChat notification signature invalid".into())
        }
        WxPayError::InvalidNotifyFormat(_)
        | WxPayError::InvalidNotifyType(_)
        | WxPayError::NotifyDecryptionError(_)
        | WxPayError::DecryptionError(_)
        | WxPayError::InvalidCiphertext(_) => {
            PaymentError::ProviderRejected("WeChat notification is malformed".into())
        }
        other => map_sdk_error(other),
    }
}

fn map_sdk_error(error: WxPayError) -> PaymentError {
    match error {
        WxPayError::NetworkError(_) | WxPayError::Timeout => {
            PaymentError::TimeoutUnknown("WeChat transport outcome is unknown".into())
        }
        WxPayError::SignatureVerificationFailed
        | WxPayError::NotifySignatureVerificationFailed
        | WxPayError::InvalidSignatureFormat(_) => {
            PaymentError::SignatureInvalid("WeChat signature verification failed".into())
        }
        WxPayError::ApiError { code, .. }
            if matches!(
                code.as_str(),
                "ORDER_NOT_EXIST" | "NOT_FOUND" | "RESOURCE_NOT_FOUND"
            ) =>
        {
            PaymentError::OrderNotFound(code)
        }
        WxPayError::ApiError { code, .. } => PaymentError::ProviderRejected(code),
        WxPayError::UnexpectedStatusCode(status) if status >= 500 => {
            PaymentError::ProviderUnavailable(format!("WeChat HTTP {status}"))
        }
        WxPayError::UnexpectedStatusCode(status) => {
            PaymentError::ProviderRejected(format!("WeChat HTTP {status}"))
        }
        WxPayError::CertificateExpired
        | WxPayError::CertificateNotFound(_)
        | WxPayError::CertificateParseError(_)
        | WxPayError::CertificateVerificationError(_)
        | WxPayError::CertificateDownloadError(_) => {
            PaymentError::ProviderUnavailable("WeChat platform trust key unavailable".into())
        }
        WxPayError::MissingConfig { field } => {
            PaymentError::PaymentConfigInvalid(format!("WeChat missing `{field}`"))
        }
        WxPayError::ConfigError { .. }
        | WxPayError::InvalidPrivateKey(_)
        | WxPayError::InvalidKey(_) => {
            PaymentError::PaymentConfigInvalid("WeChat credentials are invalid".into())
        }
        WxPayError::SignError(_) | WxPayError::RequestBuildError(_) => {
            PaymentError::Internal("WeChat request signing failed".into())
        }
        WxPayError::ResponseParseError(_)
        | WxPayError::JsonError(_)
        | WxPayError::InvalidNotifyFormat(_) => {
            PaymentError::ProviderRejected("WeChat response is malformed".into())
        }
        _ => PaymentError::Internal("WeChat adapter failure".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::notification_succeeded;

    #[test]
    fn only_success_trade_state_settles() {
        assert!(notification_succeeded("SUCCESS"));
        assert!(!notification_succeeded("PAYERROR"));
        assert!(!notification_succeeded("NOTPAY"));
        assert!(!notification_succeeded("CLOSED"));
    }
}
