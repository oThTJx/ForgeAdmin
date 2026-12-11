//! Tencent Cloud SMS verification delivery.

use crate::clock::{unix_now, utc_date};
use crate::http_body::bounded_body;
use forge_module_messaging_api::{
    DeliveryReceipt, SendError, SendErrorClass, SendFuture, SenderInfo, SmsMessage, SmsTransport,
    VerificationChannel, VerificationDelivery, VerificationDeliveryError,
    VerificationDeliveryReceipt, VerificationFuture, VerificationRequest,
};
use hmac::{Hmac, Mac};
use reqwest::{header::HeaderValue, Url};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

const DEFAULT_ENDPOINT: &str = "https://sms.tencentcloudapi.com";
const API_VERSION: &str = "2021-01-11";
const ACTION: &str = "SendSms";
const SERVICE: &str = "sms";
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone)]
pub struct TencentSmsConfig {
    secret_id: String,
    secret_key: String,
    sdk_app_id: String,
    sign_name: String,
    template_id: String,
    template_param_index: usize,
    region: String,
    endpoint: Url,
}

impl std::fmt::Debug for TencentSmsConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TencentSmsConfig")
            .field("secret_id", &self.secret_id)
            .field("secret_key", &"[redacted]")
            .field("sdk_app_id", &self.sdk_app_id)
            .field("sign_name", &self.sign_name)
            .field("template_id", &self.template_id)
            .field("template_param_index", &self.template_param_index)
            .field("region", &self.region)
            .field("endpoint", &self.endpoint.as_str())
            .finish()
    }
}

impl TencentSmsConfig {
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        secret_id: String,
        secret_key: String,
        sdk_app_id: String,
        sign_name: String,
        template_id: String,
        template_param_index: usize,
        region: String,
        endpoint: Option<String>,
    ) -> Result<Self, String> {
        if template_param_index > 9 {
            return Err("tencent_sms.template_param_index must be 0..=9".into());
        }
        let endpoint_raw = endpoint
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(DEFAULT_ENDPOINT);
        let endpoint = Url::parse(endpoint_raw)
            .map_err(|error| format!("tencent_sms.endpoint must be a valid URL: {error}"))?;
        if !matches!(endpoint.scheme(), "http" | "https") {
            return Err("tencent_sms.endpoint must use http or https".into());
        }
        Ok(Self {
            secret_id: required("secret_id", secret_id)?,
            secret_key: required("secret_key", secret_key)?,
            sdk_app_id: required("sdk_app_id", sdk_app_id)?,
            sign_name: required("sign_name", sign_name)?,
            template_id: required("template_id", template_id)?,
            template_param_index,
            region: required("region", region)?,
            endpoint,
        })
    }
}

fn required(field: &str, value: String) -> Result<String, String> {
    let value = value.trim().to_string();
    if value.is_empty() {
        Err(format!("tencent_sms.{field} required"))
    } else {
        Ok(value)
    }
}

#[derive(Debug)]
pub struct TencentSmsClient {
    config: TencentSmsConfig,
    http: reqwest::Client,
}

impl TencentSmsClient {
    pub fn new(config: TencentSmsConfig, http: reqwest::Client) -> Result<Self, String> {
        if config.endpoint.scheme() == "http" && !is_loopback_url(&config.endpoint) {
            return Err("tencent_sms.endpoint must use https outside loopback".into());
        }
        Ok(Self { config, http })
    }

    fn request_body(&self, request: &VerificationRequest) -> Result<Vec<u8>, String> {
        if request.channel != VerificationChannel::Sms {
            return Err("tencent sms received a non-sms channel".into());
        }
        validate_phone(&request.destination)?;
        let mut params = vec![String::new(); self.config.template_param_index + 1];
        params[self.config.template_param_index] = request.code.clone();
        serde_json::to_vec(&json!({
            "PhoneNumberSet": [request.destination],
            "SmsSdkAppId": self.config.sdk_app_id,
            "SignName": self.config.sign_name,
            "TemplateId": self.config.template_id,
            "TemplateParamSet": params,
        }))
        .map_err(|error| format!("tencent_sms body: {error}"))
    }

    fn signed_request(&self, body: &[u8], timestamp: u64) -> Result<reqwest::Request, String> {
        let host = host_header(&self.config.endpoint)?;
        let timestamp_text = timestamp.to_string();
        let authorization = self.authorization_for(body, &host, timestamp)?;
        let mut request = self
            .http
            .post(self.config.endpoint.clone())
            .body(body.to_vec())
            .build()
            .map_err(|error| format!("tencent_sms request build: {error}"))?;
        let headers = request.headers_mut();
        headers.insert(
            "content-type",
            HeaderValue::from_static("application/json; charset=utf-8"),
        );
        insert_header(headers, "host", &host)?;
        insert_header(headers, "x-tc-action", ACTION)?;
        insert_header(headers, "x-tc-version", API_VERSION)?;
        insert_header(headers, "x-tc-region", &self.config.region)?;
        insert_header(headers, "x-tc-timestamp", &timestamp_text)?;
        insert_header(headers, "authorization", &authorization)?;
        Ok(request)
    }

    fn authorization_for(&self, body: &[u8], host: &str, timestamp: u64) -> Result<String, String> {
        let date = utc_date(timestamp);
        let payload_hash = hex::encode(Sha256::digest(body));
        let canonical_headers =
            format!("content-type:application/json; charset=utf-8\nhost:{host}\n");
        let signed_headers = "content-type;host";
        let canonical_request =
            format!("POST\n/\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}");
        let hashed_canonical_request = hex::encode(Sha256::digest(canonical_request.as_bytes()));
        let string_to_sign = format!(
            "TC3-HMAC-SHA256\n{timestamp}\n{date}/{SERVICE}/tc3_request\n{hashed_canonical_request}"
        );
        let secret_date = hmac(
            format!("TC3{}", self.config.secret_key).as_bytes(),
            date.as_bytes(),
        )?;
        let secret_service = hmac(&secret_date, SERVICE.as_bytes())?;
        let secret_signing = hmac(&secret_service, b"tc3_request")?;
        let signature = hex::encode(hmac(&secret_signing, string_to_sign.as_bytes())?);
        Ok(format!(
            "TC3-HMAC-SHA256 Credential={}/{date}/{SERVICE}/tc3_request,SignedHeaders={signed_headers},Signature={signature}",
            self.config.secret_id
        ))
    }
}

impl VerificationDelivery for TencentSmsClient {
    fn channel(&self) -> VerificationChannel {
        VerificationChannel::Sms
    }

    fn send<'a>(
        &'a self,
        request: &'a VerificationRequest,
    ) -> VerificationFuture<'a, VerificationDeliveryReceipt> {
        Box::pin(async move {
            let body = self.request_body(request).map_err(|error| {
                if error.contains("phone") {
                    VerificationDeliveryError::InvalidDestination(error)
                } else {
                    VerificationDeliveryError::InvalidConfiguration(error)
                }
            })?;
            let timestamp = unix_now();
            let request = self
                .signed_request(&body, timestamp)
                .map_err(VerificationDeliveryError::InvalidConfiguration)?;
            let response = self.http.execute(request).await.map_err(|error| {
                VerificationDeliveryError::OutcomeUnknown(format!("tencent transport: {error}"))
            })?;
            let status = response.status();
            let bytes = bounded_body(response, MAX_RESPONSE_BYTES)
                .await
                .map_err(VerificationDeliveryError::OutcomeUnknown)?;
            let payload: TencentEnvelope =
                serde_json::from_slice(&bytes).unwrap_or_else(|_| TencentEnvelope {
                    response: TencentResponse {
                        request_id: None,
                        error: Some(TencentError {
                            code: format!("HTTP_{}", status.as_u16()),
                            message: String::from_utf8_lossy(&bytes).into_owned(),
                        }),
                        send_status_set: Vec::new(),
                    },
                });
            if status.is_server_error() {
                return Err(VerificationDeliveryError::OutcomeUnknown(format!(
                    "tencent HTTP {status}"
                )));
            }
            if let Some(error) = payload.response.error {
                return Err(VerificationDeliveryError::ProviderRejected {
                    code: error.code,
                    request_id: payload.response.request_id,
                });
            }
            let Some(status) = payload.response.send_status_set.first() else {
                return Err(VerificationDeliveryError::OutcomeUnknown(
                    "tencent response contained no send status".into(),
                ));
            };
            if status.code != "Ok" {
                return Err(VerificationDeliveryError::ProviderRejected {
                    code: status.code.clone(),
                    request_id: payload.response.request_id,
                });
            }
            tracing::info!(
                provider = "tencent_sms",
                request_id = payload.response.request_id.as_deref().unwrap_or(""),
                serial_no = %status.serial_no,
                "verification SMS accepted"
            );
            Ok(VerificationDeliveryReceipt {
                mode: forge_module_messaging_api::VerificationDeliveryMode::Live,
                provider_request_id: payload.response.request_id,
            })
        })
    }
}

fn hmac(key: &[u8], message: &[u8]) -> Result<Vec<u8>, String> {
    let mut mac = HmacSha256::new_from_slice(key)
        .map_err(|error| format!("tencent_sms signing key: {error}"))?;
    mac.update(message);
    Ok(mac.finalize().into_bytes().to_vec())
}

fn validate_phone(phone: &str) -> Result<(), String> {
    let digits = phone.strip_prefix('+').unwrap_or(phone);
    if digits.len() < 6
        || digits.len() > 15
        || !digits.chars().all(|character| character.is_ascii_digit())
    {
        return Err(format!("invalid phone: {phone}"));
    }
    Ok(())
}

fn host_header(url: &Url) -> Result<String, String> {
    let host = url
        .host_str()
        .ok_or_else(|| "tencent_sms.endpoint missing host".to_string())?;
    Ok(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    })
}

fn is_loopback_url(url: &Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "::1"))
}

fn insert_header(
    headers: &mut reqwest::header::HeaderMap,
    name: &'static str,
    value: &str,
) -> Result<(), String> {
    let value = HeaderValue::from_str(value)
        .map_err(|error| format!("tencent_sms header {name}: {error}"))?;
    headers.insert(name, value);
    Ok(())
}

#[derive(Debug, Deserialize)]
struct TencentEnvelope {
    #[serde(rename = "Response")]
    response: TencentResponse,
}

#[derive(Debug, Deserialize)]
struct TencentResponse {
    #[serde(rename = "RequestId")]
    request_id: Option<String>,
    #[serde(rename = "Error")]
    error: Option<TencentError>,
    #[serde(rename = "SendStatusSet", default)]
    send_status_set: Vec<TencentSendStatus>,
}

#[derive(Debug, Deserialize)]
struct TencentError {
    #[serde(rename = "Code")]
    code: String,
    #[serde(rename = "Message", default)]
    #[allow(dead_code)]
    message: String,
}

#[derive(Debug, Deserialize)]
struct TencentSendStatus {
    #[serde(rename = "SerialNo", default)]
    serial_no: String,
    #[serde(rename = "Code")]
    code: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> TencentSmsClient {
        let config = TencentSmsConfig::try_new(
            "test-secret-id".into(),
            "test-secret-key".into(),
            "1400000000".into(),
            "Forge".into(),
            "1234567".into(),
            0,
            "ap-guangzhou".into(),
            None,
        )
        .unwrap();
        TencentSmsClient::new(config, reqwest::Client::new()).unwrap()
    }

    #[test]
    fn produces_known_tc3_signature_vector() {
        let body = br#"{"PhoneNumberSet":["+8613900000000"],"SignName":"Forge","SmsSdkAppId":"1400000000","TemplateId":"1234567","TemplateParamSet":["654321"]}"#;
        let authorization = client()
            .authorization_for(body, "sms.tencentcloudapi.com", 1_796_860_800)
            .unwrap();
        assert_eq!(
            authorization,
            "TC3-HMAC-SHA256 Credential=test-secret-id/2026-12-10/sms/tc3_request,SignedHeaders=content-type;host,Signature=61c461741f1fa881119fba349793d89b4e4d556e1831e0b572d7c35bcc8c97a2"
        );
    }
}

// --- SmsTransport (campaign) surface -------------------------------------

impl SmsTransport for TencentSmsClient {
    fn sender(&self) -> SenderInfo {
        SenderInfo::configured("tencent_sms")
    }

    fn send_message<'a>(&'a self, message: &'a SmsMessage) -> SendFuture<'a, DeliveryReceipt> {
        Box::pin(async move {
            let params: Vec<String> = message
                .params
                .iter()
                .map(|(_, value)| value.clone())
                .collect();
            let body = serde_json::to_vec(&json!({
                "PhoneNumberSet": [message.to],
                "SmsSdkAppId": self.config.sdk_app_id,
                "SignName": message.sign_name.clone().unwrap_or_else(|| self.config.sign_name.clone()),
                "TemplateId": message.template_code,
                "TemplateParamSet": params,
            }))
            .map_err(|error| SendError::new(SendErrorClass::Permanent, error.to_string()))?;
            let timestamp = unix_now();
            let request = self
                .signed_request(&body, timestamp)
                .map_err(|error| SendError::new(SendErrorClass::Permanent, error))?;
            let response = self.http.execute(request).await.map_err(|error| {
                SendError::new(
                    SendErrorClass::UnknownOutcome,
                    format!("tencent transport: {error}"),
                )
            })?;
            let status = response.status();
            let bytes = bounded_body(response, MAX_RESPONSE_BYTES)
                .await
                .map_err(|error| SendError::new(SendErrorClass::UnknownOutcome, error))?;
            let payload: TencentEnvelope =
                serde_json::from_slice(&bytes).unwrap_or_else(|_| TencentEnvelope {
                    response: TencentResponse {
                        request_id: None,
                        error: Some(TencentError {
                            code: format!("HTTP_{}", status.as_u16()),
                            message: String::from_utf8_lossy(&bytes).into_owned(),
                        }),
                        send_status_set: Vec::new(),
                    },
                });
            if status.is_server_error() {
                return Err(SendError::new(
                    SendErrorClass::Transient,
                    format!("tencent HTTP {status}"),
                ));
            }
            if let Some(error) = payload.response.error {
                let class = classify_tencent_code(&error.code, Some(status.as_u16()));
                return Err(SendError {
                    class,
                    code: Some(error.code),
                    message: error.message,
                    retry_after: None,
                });
            }
            let Some(status) = payload.response.send_status_set.first() else {
                return Err(SendError::new(
                    SendErrorClass::UnknownOutcome,
                    "tencent response contained no send status",
                ));
            };
            if status.code != "Ok" {
                let class = classify_tencent_code(&status.code, None);
                return Err(SendError {
                    class,
                    code: Some(status.code.clone()),
                    message: format!("tencent send status {}", status.code),
                    retry_after: None,
                });
            }
            Ok(DeliveryReceipt::accepted(
                payload.response.request_id.clone(),
            ))
        })
    }
}

pub(crate) fn classify_tencent_code(code: &str, status: Option<u16>) -> SendErrorClass {
    if code.starts_with("LimitExceeded") || code.contains("FrequencyLimit") {
        return SendErrorClass::RateLimited;
    }
    if matches!(status, Some(value) if value >= 500) {
        return SendErrorClass::Transient;
    }
    SendErrorClass::Permanent
}
