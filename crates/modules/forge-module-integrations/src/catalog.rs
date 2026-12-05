//! Built-in provider catalog (non-secret metadata for Admin UI).

use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct ProviderDef {
    pub provider_key: &'static str,
    pub kind: &'static str,
    pub title_zh: &'static str,
    pub title_en: &'static str,
    pub secret_fields: &'static [&'static str],
    pub config_fields: &'static [&'static str],
}

pub fn catalog() -> &'static [ProviderDef] {
    &[
        ProviderDef {
            provider_key: "smtp",
            kind: "email",
            title_zh: "SMTP 邮件",
            title_en: "SMTP email",
            secret_fields: &["password"],
            config_fields: &["host", "port", "tls", "username", "from"],
        },
        ProviderDef {
            provider_key: "s3",
            kind: "storage",
            title_zh: "S3 / OSS 兼容存储",
            title_en: "S3-compatible storage",
            secret_fields: &["access_key", "secret_key", "signing_key"],
            config_fields: &["bucket", "region", "endpoint", "prefix", "public_base"],
        },
        ProviderDef {
            provider_key: "aliyun_sms",
            kind: "sms",
            title_zh: "阿里云短信",
            title_en: "Aliyun SMS",
            secret_fields: &["access_key_secret"],
            config_fields: &["access_key_id", "sign_name", "region"],
        },
        ProviderDef {
            provider_key: "tencent_sms",
            kind: "sms",
            title_zh: "腾讯云短信",
            title_en: "Tencent SMS",
            secret_fields: &["secret_key"],
            config_fields: &["secret_id", "sdk_app_id", "sign_name", "region"],
        },
        ProviderDef {
            provider_key: "wechat_oa",
            kind: "channel",
            title_zh: "微信公众号",
            title_en: "WeChat Official Account",
            secret_fields: &["app_secret", "token", "aes_key"],
            config_fields: &["app_id"],
        },
        ProviderDef {
            provider_key: "wechat_mnp",
            kind: "channel",
            title_zh: "微信小程序",
            title_en: "WeChat Mini Program",
            secret_fields: &["app_secret"],
            config_fields: &["app_id"],
        },
        ProviderDef {
            provider_key: "wechat_open",
            kind: "channel",
            title_zh: "微信开放平台",
            title_en: "WeChat Open Platform",
            secret_fields: &["app_secret"],
            config_fields: &["app_id"],
        },
        ProviderDef {
            provider_key: "oidc",
            kind: "auth",
            title_zh: "OIDC / 三方登录",
            title_en: "OIDC / social login",
            secret_fields: &["client_secret"],
            config_fields: &[
                "issuer",
                "client_id",
                "redirect_uri",
                "audience",
                "label",
            ],
        },
        ProviderDef {
            provider_key: "openai_compat",
            kind: "ai",
            title_zh: "OpenAI 兼容模型",
            title_en: "OpenAI-compatible model",
            secret_fields: &["api_key"],
            config_fields: &["base_url", "default_model"],
        },
        ProviderDef {
            provider_key: "wechat_pay",
            kind: "payment",
            title_zh: "微信支付",
            title_en: "WeChat Pay",
            secret_fields: &[
                "api_v3_key",
                "private_key",
                "cert_serial",
                "platform_public_key",
            ],
            config_fields: &["mch_id", "app_id", "notify_url", "sandbox"],
        },
        ProviderDef {
            provider_key: "alipay",
            kind: "payment",
            title_zh: "支付宝",
            title_en: "Alipay",
            secret_fields: &["private_key", "alipay_public_key"],
            config_fields: &["app_id", "notify_url", "sandbox"],
        },
    ]
}

pub fn catalog_json() -> Value {
    json!(catalog()
        .iter()
        .map(|p| json!({
            "provider_key": p.provider_key,
            "kind": p.kind,
            "title": { "zh-CN": p.title_zh, "en-US": p.title_en },
            "secret_fields": p.secret_fields,
            "config_fields": p.config_fields,
        }))
        .collect::<Vec<_>>())
}

pub fn find(provider_key: &str) -> Option<&'static ProviderDef> {
    catalog().iter().find(|p| p.provider_key == provider_key)
}
