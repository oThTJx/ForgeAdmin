//! Typed settings keys owned by this module: system transactional channel
//! (`system_channel.*`, deployment/control only, design §13).

use forge_contracts::settings::{SettingsKey, SettingsScope};

pub fn settings_keys() -> Vec<SettingsKey> {
    use SettingsScope::Deployment;
    vec![
        SettingsKey::string("system_channel.smtp.host", Deployment, "")
            .group("system_channel")
            .title_i18n("SMTP 主机", "SMTP host")
            .description("Transactional email SMTP host (control plane only)"),
        SettingsKey::int("system_channel.smtp.port", Deployment, 587)
            .group("system_channel")
            .title_i18n("SMTP 端口", "SMTP port"),
        SettingsKey::bool("system_channel.smtp.secure", Deployment, true)
            .group("system_channel")
            .title_i18n("SMTP TLS", "SMTP TLS"),
        SettingsKey::string("system_channel.smtp.username", Deployment, "")
            .group("system_channel")
            .title_i18n("SMTP 用户名", "SMTP username"),
        SettingsKey::string("system_channel.smtp.password", Deployment, "")
            .group("system_channel")
            .title_i18n("SMTP 密码", "SMTP password")
            .description("Encrypted at rest; masked in API responses"),
        SettingsKey::string("system_channel.smtp.from", Deployment, "")
            .group("system_channel")
            .title_i18n("SMTP 发件人", "SMTP from"),
        SettingsKey::string("system_channel.sms.provider", Deployment, "")
            .group("system_channel")
            .title_i18n("短信供应商", "SMS provider"),
        SettingsKey::string("system_channel.sms.access_key", Deployment, "")
            .group("system_channel")
            .title_i18n("短信 Access Key", "SMS access key")
            .description("Encrypted at rest; masked in API responses"),
        SettingsKey::string("system_channel.sms.secret_key", Deployment, "")
            .group("system_channel")
            .title_i18n("短信 Secret Key", "SMS secret key")
            .description("Encrypted at rest; masked in API responses"),
        SettingsKey::string("system_channel.sms.sign_name", Deployment, "")
            .group("system_channel")
            .title_i18n("短信签名", "SMS sign name"),
    ]
}

pub fn is_secret_key(key: &str) -> bool {
    let last = key.rsplit('.').next().unwrap_or(key);
    last.contains("password") || last.contains("secret") || last == "access_key"
}

/// Environment variable for a `system_channel.*` key (strip SKU / env fallback).
pub fn system_channel_env_name(key: &str) -> Option<&'static str> {
    match key {
        "system_channel.smtp.host" => Some("FORGE_SYSTEM_SMTP_HOST"),
        "system_channel.smtp.port" => Some("FORGE_SYSTEM_SMTP_PORT"),
        "system_channel.smtp.secure" => Some("FORGE_SYSTEM_SMTP_SECURE"),
        "system_channel.smtp.username" => Some("FORGE_SYSTEM_SMTP_USERNAME"),
        "system_channel.smtp.password" => Some("FORGE_SYSTEM_SMTP_PASSWORD"),
        "system_channel.smtp.from" => Some("FORGE_SYSTEM_SMTP_FROM"),
        "system_channel.sms.provider" => Some("FORGE_SYSTEM_SMS_PROVIDER"),
        "system_channel.sms.access_key" => Some("FORGE_SYSTEM_SMS_ACCESS_KEY"),
        "system_channel.sms.secret_key" => Some("FORGE_SYSTEM_SMS_SECRET_KEY"),
        "system_channel.sms.sign_name" => Some("FORGE_SYSTEM_SMS_SIGN_NAME"),
        _ => None,
    }
}

/// Env value coerced to the key's typed JSON value.
pub fn system_channel_env_value(
    key: &str,
    value_type: forge_contracts::settings::SettingsValueType,
) -> Option<serde_json::Value> {
    let raw = std::env::var(system_channel_env_name(key)?).ok()?;
    let raw = raw.trim();
    match value_type {
        forge_contracts::settings::SettingsValueType::String => {
            Some(serde_json::Value::String(raw.to_string()))
        }
        forge_contracts::settings::SettingsValueType::Int => {
            raw.parse::<i64>().ok().map(serde_json::Value::from)
        }
        forge_contracts::settings::SettingsValueType::Bool => {
            match raw.to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" => Some(serde_json::Value::Bool(true)),
                "0" | "false" | "no" => Some(serde_json::Value::Bool(false)),
                _ => None,
            }
        }
    }
}
