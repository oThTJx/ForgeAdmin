//! Aliyun Dysmsapi OpenAPI V3 verification delivery.

use crate::clock::{unix_now, utc_timestamp};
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
use uuid::Uuid;

const DEFAULT_ENDPOINT: &str = "https://dysmsapi.aliyuncs.com";
const API_VERSION: &str = "2017-05-25";
const ACTION: &str = "SendSms";
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone)]
pub struct AliyunSmsConfig {
    access_key_id: String,
    access_key_secret: String,
    sign_name: String,
    template_code: String,
    template_param_key: String,
    region: String,
    endpoint: Url,
}

impl std::fmt::Debug for AliyunSmsConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AliyunSmsConfig")
            .field("access_key_id", &self.access_key_id)
            .field("access_key_secret", &"[redacted]")
            .field("sign_name", &self.sign_name)
            .field("template_code", &self.template_code)
            .field("template_param_key", &self.template_param_key)
            .field("region", &self.region)
            .field("endpoint", &self.endpoint.as_str())
            .finish()
    }
}

impl AliyunSmsConfig {
    pub fn try_new(
        access_key_id: String,
        access_key_secret: String,
        sign_name: String,
        template_code: String,
        template_param_key: String,
        region: String,
        endpoint: Option<String>,
    ) -> Result<Self, String> {
        let access_key_id = required("access_key_id", access_key_id)?;
        let access_key_secret = required("access_key_secret", access_key_secret)?;
        let sign_name = required("sign_name", sign_name)?;
        let template_code = required("template_code", template_code)?;
        let template_param_key = required("template_param_key", template_param_key)?;
        let region = required("region", region)?;
        let endpoint_raw = endpoint
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(DEFAULT_ENDPOINT);
        let endpoint = Url::parse(endpoint_raw)
            .map_err(|error| format!("aliyun_sms.endpoint must be a valid URL: {error}"))?;
        if !matches!(endpoint.scheme(), "http" | "https") {
            return Err("aliyun_sms.endpoint must use http or https".into());
        }
        Ok(Self {
            access_key_id,
            access_key_secret,
            sign_name,
            template_code,
            template_param_key,
            region,
            endpoint,
        })
    }
}

fn required(field: &str, value: String) -> Result<String, String> {
    let value = value.trim().to_string();
    if value.is_empty() {
        Err(format!("aliyun_sms.{field} required"))
    } else {
        Ok(value)
    }
}

#[derive(Debug)]
pub struct AliyunSmsClient {
    config: AliyunSmsConfig,
    http: reqwest::Client,
}

impl AliyunSmsClient {
    pub fn new(config: AliyunSmsConfig, http: reqwest::Client) -> Result<Self, String> {
        if config.endpoint.scheme() == "http" && !is_loopback_url(&config.endpoint) {
            return Err("aliyun_sms.endpoint must use https outside loopback".into());
        }
        Ok(Self { config, http })
    }

    fn request_body(&self, request: &VerificationRequest) -> Result<Vec<u8>, String> {
        if request.channel != VerificationChannel::Sms {
            return Err("aliyun sms received a non-sms channel".into());
        }
        validate_phone(&request.destination)?;
        let params = serde_json::to_string(&json!({
            self.config.template_param_key.clone(): request.code.clone()
        }))
        .map_err(|error| format!("aliyun_sms template params: {error}"))?;
        serde_json::to_vec(&json!({
            "PhoneNumbers": request.destination,
            "SignName": self.config.sign_name,
            "TemplateCode": self.config.template_code,
            "TemplateParam": params,
        }))
        .map_err(|error| format!("aliyun_sms body: {error}"))
    }

    fn signed_request(
        &self,
        body: &[u8],
        now: &str,
        nonce: &str,
    ) -> Result<reqwest::Request, String> {
        let host = host_header(&self.config.endpoint)?;
        let content_hash = hex::encode(Sha256::digest(body));
        let authorization = self.authorization_for(body, now, nonce)?;
        let mut request = self
            .http
            .post(self.config.endpoint.clone())
            .body(body.to_vec())
            .build()
            .map_err(|error| format!("aliyun_sms request build: {error}"))?;
        let headers = request.headers_mut();
        headers.insert(
            "content-type",
            HeaderValue::from_static("application/json; charset=utf-8"),
        );
        insert_header(headers, "host", &host)?;
        insert_header(headers, "x-acs-action", ACTION)?;
        insert_header(headers, "x-acs-content-sha256", &content_hash)?;
        insert_header(headers, "x-acs-date", now)?;
        insert_header(headers, "x-acs-region-id", &self.config.region)?;
        insert_header(headers, "x-acs-signature-nonce", nonce)?;
        insert_header(headers, "x-acs-version", API_VERSION)?;
        insert_header(headers, "authorization", &authorization)?;
        Ok(request)
    }

    fn authorization_for(&self, body: &[u8], now: &str, nonce: &str) -> Result<String, String> {
        let host = host_header(&self.config.endpoint)?;
        let content_hash = hex::encode(Sha256::digest(body));
        let content_type = "application/json; charset=utf-8";
        let signed_headers =
            "content-type;host;x-acs-action;x-acs-content-sha256;x-acs-date;x-acs-region-id;x-acs-signature-nonce;x-acs-version";
        let canonical_headers = format!(
            "content-type:{content_type}\nhost:{host}\nx-acs-action:{ACTION}\nx-acs-content-sha256:{content_hash}\nx-acs-date:{now}\nx-acs-region-id:{}\nx-acs-signature-nonce:{nonce}\nx-acs-version:{API_VERSION}\n",
            self.config.region
        );
        let canonical_request =
            format!("POST\n/\n\n{canonical_headers}\n{signed_headers}\n{content_hash}");
        let hashed_canonical_request = hex::encode(Sha256::digest(canonical_request.as_bytes()));
        let string_to_sign = format!("ACS3-HMAC-SHA256\n{hashed_canonical_request}");
        let mut mac = HmacSha256::new_from_slice(self.config.access_key_secret.as_bytes())
            .map_err(|error| format!("aliyun_sms signing key: {error}"))?;
        mac.update(string_to_sign.as_bytes());
        let signature = hex::encode(mac.finalize().into_bytes());
        Ok(format!(
            "ACS3-HMAC-SHA256 Credential={},SignedHeaders={signed_headers},Signature={signature}",
            self.config.access_key_id
        ))
    }
}

impl VerificationDelivery for AliyunSmsClient {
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
            let now = utc_timestamp(unix_now());
            let nonce = Uuid::new_v4().simple().to_string();
            let request = self
                .signed_request(&body, &now, &nonce)
                .map_err(VerificationDeliveryError::InvalidConfiguration)?;
            let response = self.http.execute(request).await.map_err(|error| {
                VerificationDeliveryError::OutcomeUnknown(format!("aliyun transport: {error}"))
            })?;
            let status = response.status();
            let bytes = bounded_body(response, MAX_RESPONSE_BYTES)
                .await
                .map_err(VerificationDeliveryError::OutcomeUnknown)?;
            let payload: AliyunResponse =
                serde_json::from_slice(&bytes).unwrap_or(AliyunResponse {
                    code: if status.is_success() {
                        "OK".into()
                    } else {
                        format!("HTTP_{}", status.as_u16())
                    },
                    message: String::from_utf8_lossy(&bytes).into_owned(),
                    request_id: None,
                    biz_id: None,
                });
            if status.is_server_error() {
                return Err(VerificationDeliveryError::OutcomeUnknown(format!(
                    "aliyun HTTP {status}: {}",
                    payload.message
                )));
            }
            if !status.is_success() || payload.code != "OK" {
                return Err(VerificationDeliveryError::ProviderRejected {
                    code: payload.code,
                    request_id: payload.request_id,
                });
            }
            tracing::info!(
                provider = "aliyun_sms",
                request_id = payload.request_id.as_deref().unwrap_or(""),
                biz_id = payload.biz_id.as_deref().unwrap_or(""),
                "verification SMS accepted"
            );
            Ok(VerificationDeliveryReceipt {
                mode: forge_module_messaging_api::VerificationDeliveryMode::Live,
                provider_request_id: payload.request_id,
            })
        })
    }
}

#[derive(Debug, Deserialize)]
struct AliyunResponse {
    #[serde(rename = "Code")]
    code: String,
    #[serde(rename = "Message", default)]
    message: String,
    #[serde(rename = "RequestId")]
    request_id: Option<String>,
    #[serde(rename = "BizId")]
    biz_id: Option<String>,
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
        .ok_or_else(|| "aliyun_sms.endpoint missing host".to_string())?;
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
        .map_err(|error| format!("aliyun_sms header {name}: {error}"))?;
    headers.insert(name, value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_sms_channel() {
        let config = AliyunSmsConfig::try_new(
            "ak".into(),
            "secret".into(),
            "Forge".into(),
            "SMS_1".into(),
            "code".into(),
            "cn-hangzhou".into(),
            None,
        )
        .unwrap();
        let client = AliyunSmsClient::new(config, reqwest::Client::new()).unwrap();
        let request = VerificationRequest {
            channel: VerificationChannel::Email,
            challenge_key: "challenge-1".into(),
            destination: "member@example.com".into(),
            code: "123456".into(),
            expires_in_secs: 300,
            locale: forge_module_messaging_api::MessageLocale::default(),
        };
        assert!(client.request_body(&request).is_err());
    }

    #[test]
    fn produces_official_acs3_signature_vector() {
        let config = AliyunSmsConfig::try_new(
            "test-access-key".into(),
            "test-access-secret".into(),
            "Forge".into(),
            "SMS_123456".into(),
            "code".into(),
            "cn-hangzhou".into(),
            None,
        )
        .unwrap();
        let client = AliyunSmsClient::new(config, reqwest::Client::new()).unwrap();
        let body = br#"{"PhoneNumbers":"+8613900000000","SignName":"Forge","TemplateCode":"SMS_123456","TemplateParam":"{\"code\":\"123456\"}"}"#;
        let authorization = client
            .authorization_for(
                body,
                "2026-12-10T00:00:00Z",
                "0123456789abcdef0123456789abcdef",
            )
            .unwrap();
        assert_eq!(
            authorization,
            "ACS3-HMAC-SHA256 Credential=test-access-key,SignedHeaders=content-type;host;x-acs-action;x-acs-content-sha256;x-acs-date;x-acs-region-id;x-acs-signature-nonce;x-acs-version,Signature=0ab83fe722a512ffe0bccda4d5e017193f599293485af04f60a2ce1837e63877"
        );
    }
}

// --- SmsTransport (campaign) surface -------------------------------------

impl SmsTransport for AliyunSmsClient {
    fn sender(&self) -> SenderInfo {
        SenderInfo::configured("aliyun_sms")
    }

    fn send_message<'a>(&'a self, message: &'a SmsMessage) -> SendFuture<'a, DeliveryReceipt> {
        Box::pin(async move {
            let params_stream = serde_json::to_string(
                &message
                    .params
                    .iter()
                    .map(|(key, value)| (key.clone(), json!(value)))
                    .collect::<serde_json::Map<String, serde_json::Value>>(),
            )
            .map_err(|error| SendError::new(SendErrorClass::Permanent, error.to_string()))?;
            let body = serde_json::to_vec(&json!({
                "PhoneNumbers": message.to,
                "SignName": message.sign_name.clone().unwrap_or_else(|| self.config.sign_name.clone()),
                "TemplateCode": message.template_code,
                "TemplateParam": params_stream,
            }))
            .map_err(|error| SendError::new(SendErrorClass::Permanent, error.to_string()))?;
            let now = utc_timestamp(unix_now());
            let nonce = Uuid::new_v4().simple().to_string();
            let request = self
                .signed_request(&body, &now, &nonce)
                .map_err(|error| SendError::new(SendErrorClass::Permanent, error))?;
            let response = self.http.execute(request).await.map_err(|error| {
                SendError::new(
                    SendErrorClass::UnknownOutcome,
                    format!("aliyun transport: {error}"),
                )
            })?;
            let status = response.status();
            let bytes = bounded_body(response, MAX_RESPONSE_BYTES)
                .await
                .map_err(|error| SendError::new(SendErrorClass::UnknownOutcome, error))?;
            let payload: AliyunResponse =
                serde_json::from_slice(&bytes).unwrap_or(AliyunResponse {
                    code: if status.is_success() {
                        "OK".into()
                    } else {
                        format!("HTTP_{}", status.as_u16())
                    },
                    message: String::from_utf8_lossy(&bytes).into_owned(),
                    request_id: None,
                    biz_id: None,
                });
            let class = classify_aliyun_code(&payload.code, Some(status.as_u16()));
            if status.is_server_error() || !status.is_success() || payload.code != "OK" {
                return Err(SendError {
                    class,
                    code: Some(payload.code),
                    message: payload.message,
                    retry_after: None,
                });
            }
            Ok(DeliveryReceipt::accepted(payload.biz_id.or(payload.request_id)))
        })
    }
}

pub(crate) fn classify_aliyun_code(code: &str, status: Option<u16>) -> SendErrorClass {
    if code.contains("BUSINESS_LIMIT")
        || code.contains("AMOUNT_NOT_ENOUGH")
        || code.contains("DAY_LIMIT")
    {
        return SendErrorClass::RateLimited;
    }
    if matches!(status, Some(value) if value >= 500) {
        return SendErrorClass::Transient;
    }
    SendErrorClass::Permanent
}
