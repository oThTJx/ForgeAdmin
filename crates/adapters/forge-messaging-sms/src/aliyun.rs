//! Aliyun Dysmsapi OpenAPI V3 verification delivery.

use forge_module_messaging_api::{
    VerificationChannel, VerificationDelivery, VerificationDeliveryError,
    VerificationDeliveryReceipt, VerificationFuture, VerificationRequest,
};
use hmac::{Hmac, Mac};
use reqwest::{header::HeaderValue, Url};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const DEFAULT_ENDPOINT: &str = "https://dysmsapi.aliyuncs.com";
const API_VERSION: &str = "2017-05-25";
const ACTION: &str = "SendSms";
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone)]
pub struct AliyunSmsConfig {
    access_key_id: String,
    access_key_secret: String,
    sign_name: String,
    template_code: String,
    template_param_key: String,
    region: String,
    endpoint: Url,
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

    fn authorization_for(
        &self,
        body: &[u8],
        now: &str,
        nonce: &str,
    ) -> Result<String, String> {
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
            let now = utc_now();
            let nonce = Uuid::new_v4().simple().to_string();
            let request = self
                .signed_request(&body, &now, &nonce)
                .map_err(VerificationDeliveryError::InvalidConfiguration)?;
            let response = self.http.execute(request).await.map_err(|error| {
                VerificationDeliveryError::OutcomeUnknown(format!("aliyun transport: {error}"))
            })?;
            let status = response.status();
            let bytes = response
                .bytes()
                .await
                .map_err(|error| VerificationDeliveryError::OutcomeUnknown(error.to_string()))?;
            if bytes.len() > MAX_RESPONSE_BYTES {
                return Err(VerificationDeliveryError::OutcomeUnknown(
                    "aliyun response exceeded 64 KiB".into(),
                ));
            }
            let payload: AliyunResponse = serde_json::from_slice(&bytes).unwrap_or(AliyunResponse {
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

fn utc_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let days = seconds / 86_400;
    let day_seconds = seconds % 86_400;
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        day_seconds / 3_600,
        (day_seconds % 3_600) / 60,
        day_seconds % 60
    )
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_now_has_rfc3339_shape() {
        let now = utc_now();
        assert!(now.ends_with('Z'));
        assert_eq!(now.len(), 20);
    }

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
            destination: "member@example.com".into(),
            code: "123456".into(),
            expires_in_secs: 300,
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
            .authorization_for(body, "2026-12-10T00:00:00Z", "0123456789abcdef0123456789abcdef")
            .unwrap();
        assert_eq!(
            authorization,
            "ACS3-HMAC-SHA256 Credential=test-access-key,SignedHeaders=content-type;host;x-acs-action;x-acs-content-sha256;x-acs-date;x-acs-region-id;x-acs-signature-nonce;x-acs-version,Signature=0ab83fe722a512ffe0bccda4d5e017193f599293485af04f60a2ce1837e63877"
        );
    }
}
