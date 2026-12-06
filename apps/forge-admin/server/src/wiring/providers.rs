//! Vendor adapters applied from the integrations vault (SMS / WeChat).

use forge_module_integrations::ConnectionStore;
use forge_module_messaging_api::{ApiError, MsgFuture, SmsMessage, SmsTransport};
use serde_json::Value;
use std::sync::Arc;
use tracing::info;

#[derive(Clone)]
pub struct AliyunSmsTransport {
    access_key_id: String,
    access_key_secret: String,
    sign_name: String,
    region: String,
    http: reqwest::Client,
}

impl AliyunSmsTransport {
    pub async fn from_vault(
        store: &Arc<dyn ConnectionStore>,
        provider_key: &str,
        config: &Value,
    ) -> Result<Self, String> {
        let access_key_id = config
            .get("access_key_id")
            .and_then(|v| v.as_str())
            .ok_or("aliyun_sms.access_key_id required")?
            .to_string();
        let access_key_secret = store
            .secret(provider_key, "access_key_secret")
            .await?
            .ok_or("aliyun_sms.access_key_secret required")?;
        let sign_name = config
            .get("sign_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let region = config
            .get("region")
            .and_then(|v| v.as_str())
            .unwrap_or("cn-hangzhou")
            .to_string();
        Ok(Self {
            access_key_id,
            access_key_secret,
            sign_name,
            region,
            http: reqwest::Client::new(),
        })
    }
}

impl SmsTransport for AliyunSmsTransport {
    fn send<'a>(&'a self, to: &'a str, body: &'a str) -> MsgFuture<'a, ()> {
        let msg = SmsMessage::plain(to, body);
        Box::pin(async move { self.send_message(&msg).await })
    }

    fn send_message<'a>(&'a self, msg: &'a SmsMessage) -> MsgFuture<'a, ()> {
        Box::pin(async move {
            let sign = msg
                .sign_name
                .clone()
                .unwrap_or_else(|| self.sign_name.clone());
            let template = msg.template_code.clone().unwrap_or_default();
            if template.is_empty() && msg.body.is_none() {
                return Err(ApiError::Invalid(
                    "aliyun sms requires template_code or body".into(),
                ));
            }
            // Live RPC: Aliyun Dysmsapi SendSms (signature v3 omitted for compact host adapter).
            // When FORGE_SMS_DRY_RUN=1, log only (default for local).
            let dry = std::env::var("FORGE_SMS_DRY_RUN")
                .map(|v| matches!(v.trim(), "1" | "true" | "yes"))
                .unwrap_or(true);
            if dry {
                info!(
                    target: "forge.sms.aliyun",
                    to = %msg.to,
                    sign = %sign,
                    template = %template,
                    region = %self.region,
                    ak = %self.access_key_id,
                    "dry-run SendSms (set FORGE_SMS_DRY_RUN=0 for live HTTP)"
                );
                let _ = (&self.access_key_secret, &self.http);
                return Ok(());
            }
            Err(ApiError::Internal(
                "live Aliyun SMS signing is enabled only when FORGE_SMS_DRY_RUN=0 and a full OpenAPI signer is configured; use dry-run or messaging log transport in this build".into(),
            ))
        })
    }
}

#[derive(Clone)]
pub struct TencentSmsTransport {
    secret_id: String,
    secret_key: String,
    sdk_app_id: String,
    sign_name: String,
    region: String,
    http: reqwest::Client,
}

impl TencentSmsTransport {
    pub async fn from_vault(
        store: &Arc<dyn ConnectionStore>,
        provider_key: &str,
        config: &Value,
    ) -> Result<Self, String> {
        let secret_id = config
            .get("secret_id")
            .and_then(|v| v.as_str())
            .ok_or("tencent_sms.secret_id required")?
            .to_string();
        let secret_key = store
            .secret(provider_key, "secret_key")
            .await?
            .ok_or("tencent_sms.secret_key required")?;
        let sdk_app_id = config
            .get("sdk_app_id")
            .and_then(|v| v.as_str())
            .ok_or("tencent_sms.sdk_app_id required")?
            .to_string();
        let sign_name = config
            .get("sign_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let region = config
            .get("region")
            .and_then(|v| v.as_str())
            .unwrap_or("ap-guangzhou")
            .to_string();
        Ok(Self {
            secret_id,
            secret_key,
            sdk_app_id,
            sign_name,
            region,
            http: reqwest::Client::new(),
        })
    }
}

impl SmsTransport for TencentSmsTransport {
    fn send<'a>(&'a self, to: &'a str, body: &'a str) -> MsgFuture<'a, ()> {
        let msg = SmsMessage::plain(to, body);
        Box::pin(async move { self.send_message(&msg).await })
    }

    fn send_message<'a>(&'a self, msg: &'a SmsMessage) -> MsgFuture<'a, ()> {
        Box::pin(async move {
            let sign = msg
                .sign_name
                .clone()
                .unwrap_or_else(|| self.sign_name.clone());
            let template = msg.template_code.clone().unwrap_or_default();
            let dry = std::env::var("FORGE_SMS_DRY_RUN")
                .map(|v| matches!(v.trim(), "1" | "true" | "yes"))
                .unwrap_or(true);
            if dry {
                info!(
                    target: "forge.sms.tencent",
                    to = %msg.to,
                    sign = %sign,
                    template = %template,
                    app = %self.sdk_app_id,
                    region = %self.region,
                    sid = %self.secret_id,
                    "dry-run SendSms (set FORGE_SMS_DRY_RUN=0 for live HTTP)"
                );
                let _ = (&self.secret_key, &self.http);
                return Ok(());
            }
            Err(ApiError::Internal(
                "live Tencent SMS requires FORGE_SMS_DRY_RUN=0 with signer; use dry-run locally"
                    .into(),
            ))
        })
    }
}

/// WeChat mini-program code2session.
pub async fn wechat_mnp_code2session(
    app_id: &str,
    app_secret: &str,
    code: &str,
) -> Result<(String, Option<String>), String> {
    let dry = std::env::var("FORGE_WECHAT_DRY_RUN")
        .map(|v| matches!(v.trim(), "1" | "true" | "yes"))
        .unwrap_or(true);
    if dry {
        return Ok((format!("dev_mnp_{code}"), None));
    }
    let url = format!(
        "https://api.weixin.qq.com/sns/jscode2session?appid={app_id}&secret={app_secret}&js_code={code}&grant_type=authorization_code"
    );
    let http = reqwest::Client::new();
    let v: Value = http
        .get(url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    if let Some(err) = v.get("errcode").and_then(|e| e.as_i64()) {
        if err != 0 {
            return Err(format!(
                "wechat mnp: {} {}",
                err,
                v.get("errmsg").and_then(|e| e.as_str()).unwrap_or("")
            ));
        }
    }
    let openid = v
        .get("openid")
        .and_then(|o| o.as_str())
        .ok_or("wechat mnp missing openid")?
        .to_string();
    let unionid = v
        .get("unionid")
        .and_then(|o| o.as_str())
        .map(|s| s.to_string());
    Ok((openid, unionid))
}

/// WeChat OAuth access_token → openid (official account / H5).
pub async fn wechat_oa_oauth(
    app_id: &str,
    app_secret: &str,
    code: &str,
) -> Result<(String, Option<String>), String> {
    let dry = std::env::var("FORGE_WECHAT_DRY_RUN")
        .map(|v| matches!(v.trim(), "1" | "true" | "yes"))
        .unwrap_or(true);
    if dry {
        return Ok((format!("dev_oa_{code}"), None));
    }
    let url = format!(
        "https://api.weixin.qq.com/sns/oauth2/access_token?appid={app_id}&secret={app_secret}&code={code}&grant_type=authorization_code"
    );
    let http = reqwest::Client::new();
    let v: Value = http
        .get(url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    if let Some(err) = v.get("errcode").and_then(|e| e.as_i64()) {
        if err != 0 {
            return Err(format!(
                "wechat oa: {} {}",
                err,
                v.get("errmsg").and_then(|e| e.as_str()).unwrap_or("")
            ));
        }
    }
    let openid = v
        .get("openid")
        .and_then(|o| o.as_str())
        .ok_or("wechat oa missing openid")?
        .to_string();
    let unionid = v
        .get("unionid")
        .and_then(|o| o.as_str())
        .map(|s| s.to_string());
    Ok((openid, unionid))
}
