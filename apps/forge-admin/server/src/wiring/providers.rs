//! Vendor adapters applied from the integrations vault.

use forge_messaging_sms::{AliyunSmsClient, AliyunSmsConfig, TencentSmsClient, TencentSmsConfig};
use forge_module_integrations::{ConnectionScope, ConnectionStore};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

pub async fn aliyun_sms_from_vault(
    store: &Arc<dyn ConnectionStore>,
    provider_key: &str,
    config: &Value,
) -> Result<AliyunSmsClient, String> {
    let access_key_id = text(config, "access_key_id")?;
    let access_key_secret = store
        .secret(
            &ConnectionScope::Deployment,
            provider_key,
            "access_key_secret",
        )
        .await?
        .ok_or("aliyun_sms.access_key_secret required")?;
    AliyunSmsClient::new(
        AliyunSmsConfig::try_new(
            access_key_id,
            access_key_secret,
            text(config, "sign_name")?,
            text(config, "template_code")?,
            config
                .get("template_param_key")
                .and_then(Value::as_str)
                .unwrap_or("code")
                .to_string(),
            config
                .get("region")
                .and_then(Value::as_str)
                .unwrap_or("cn-hangzhou")
                .to_string(),
            config
                .get("endpoint")
                .and_then(Value::as_str)
                .map(str::to_string),
        )?,
        sms_http_client()?,
    )
}

pub async fn tencent_sms_from_vault(
    store: &Arc<dyn ConnectionStore>,
    provider_key: &str,
    config: &Value,
) -> Result<TencentSmsClient, String> {
    let secret_key = store
        .secret(&ConnectionScope::Deployment, provider_key, "secret_key")
        .await?
        .ok_or("tencent_sms.secret_key required")?;
    let template_param_index = config
        .get("template_param_index")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    TencentSmsClient::new(
        TencentSmsConfig::try_new(
            text(config, "secret_id")?,
            secret_key,
            text(config, "sdk_app_id")?,
            text(config, "sign_name")?,
            text(config, "template_id")?,
            template_param_index,
            config
                .get("region")
                .and_then(Value::as_str)
                .unwrap_or("ap-guangzhou")
                .to_string(),
            config
                .get("endpoint")
                .and_then(Value::as_str)
                .map(str::to_string),
        )?,
        sms_http_client()?,
    )
}

fn sms_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| format!("sms http client: {error}"))
}

fn text(config: &Value, field: &str) -> Result<String, String> {
    config
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("SMS provider field `{field}` required"))
}

/// WeChat mini-program code2session.
pub async fn wechat_mnp_code2session(
    app_id: &str,
    app_secret: &str,
    code: &str,
) -> Result<(String, Option<String>), String> {
    let dry = std::env::var("FORGE_WECHAT_DRY_RUN")
        .map(|value| matches!(value.trim(), "1" | "true" | "yes"))
        .unwrap_or(true);
    if dry {
        return Ok((format!("dev_mnp_{code}"), None));
    }
    let url = format!(
        "https://api.weixin.qq.com/sns/jscode2session?appid={app_id}&secret={app_secret}&js_code={code}&grant_type=authorization_code"
    );
    let http = reqwest::Client::new();
    let value: Value = http
        .get(url)
        .send()
        .await
        .map_err(|error| error.to_string())?
        .json()
        .await
        .map_err(|error| error.to_string())?;
    if let Some(err) = value.get("errcode").and_then(Value::as_i64) {
        if err != 0 {
            return Err(format!(
                "wechat mnp: {} {}",
                err,
                value.get("errmsg").and_then(Value::as_str).unwrap_or("")
            ));
        }
    }
    let openid = value
        .get("openid")
        .and_then(Value::as_str)
        .ok_or("wechat mnp missing openid")?
        .to_string();
    let unionid = value
        .get("unionid")
        .and_then(Value::as_str)
        .map(str::to_string);
    Ok((openid, unionid))
}

/// WeChat OAuth access_token → openid (Official Account / H5).
pub async fn wechat_oa_oauth(
    app_id: &str,
    app_secret: &str,
    code: &str,
) -> Result<(String, Option<String>), String> {
    let dry = std::env::var("FORGE_WECHAT_DRY_RUN")
        .map(|value| matches!(value.trim(), "1" | "true" | "yes"))
        .unwrap_or(true);
    if dry {
        return Ok((format!("dev_oa_{code}"), None));
    }
    let url = format!(
        "https://api.weixin.qq.com/sns/oauth2/access_token?appid={app_id}&secret={app_secret}&code={code}&grant_type=authorization_code"
    );
    let http = reqwest::Client::new();
    let value: Value = http
        .get(url)
        .send()
        .await
        .map_err(|error| error.to_string())?
        .json()
        .await
        .map_err(|error| error.to_string())?;
    if let Some(err) = value.get("errcode").and_then(Value::as_i64) {
        if err != 0 {
            return Err(format!(
                "wechat oa: {} {}",
                err,
                value.get("errmsg").and_then(Value::as_str).unwrap_or("")
            ));
        }
    }
    let openid = value
        .get("openid")
        .and_then(Value::as_str)
        .ok_or("wechat oa missing openid")?
        .to_string();
    let unionid = value
        .get("unionid")
        .and_then(Value::as_str)
        .map(str::to_string);
    Ok((openid, unionid))
}
