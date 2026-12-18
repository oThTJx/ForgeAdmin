//! Vault → driver construction for HotSwap apply (kept out of IntegrationsRuntime).

use forge_contracts::storage::{ObjectBackendRef, ObjectStore};
use forge_messaging_smtp::{SmtpConfig, SmtpTls};
use forge_module_integrations::{ConnectionScope, ConnectionStore};
use forge_storage::LocalObjectStore;
use forge_storage_s3::{S3AddressingStyle, S3CredentialMode, S3ObjectStore};
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub async fn smtp_from_row(
    config: &Value,
    store: &Arc<dyn ConnectionStore>,
    provider_key: &str,
) -> Result<SmtpConfig, String> {
    let host = config
        .get("host")
        .and_then(|v| v.as_str())
        .ok_or("smtp.host required")?
        .to_string();
    let from = config
        .get("from")
        .and_then(|v| v.as_str())
        .ok_or("smtp.from required")?
        .to_string();
    let port = config.get("port").and_then(|v| v.as_u64()).unwrap_or(587) as u16;
    let raw = config
        .get("tls")
        .and_then(|v| v.as_str())
        .unwrap_or("starttls");
    let tls = SmtpTls::parse(raw)?;
    let username = config
        .get("username")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    let password = store
        .secret(&ConnectionScope::Deployment, provider_key, "password")
        .await?;
    let reply_to = config
        .get("reply_to")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::parse)
        .transpose()
        .map_err(|error| format!("smtp.reply_to: {error}"))?;
    let from_name = config
        .get("from_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    Ok(SmtpConfig {
        host,
        port,
        username,
        password,
        from,
        from_name,
        tls,
        reply_to,
        connection_timeout: Duration::from_secs(positive_timeout(
            config,
            "connection_timeout_seconds",
            10,
        )?),
        timeout: Duration::from_secs(positive_timeout(config, "timeout_seconds", 20)?),
    })
}

fn positive_timeout(config: &Value, field: &str, default: u64) -> Result<u64, String> {
    match config.get(field).and_then(Value::as_u64) {
        Some(0) => Err(format!("smtp.{field} must be > 0")),
        Some(value) => Ok(value),
        None => Ok(default),
    }
}

pub fn s3_config_from_values(
    config: &Value,
    access_key_id: Option<String>,
    secret_access_key: Option<String>,
    session_token: Option<String>,
    external_id: Option<String>,
) -> Result<forge_storage_s3::S3Config, String> {
    let bucket = config
        .get("bucket")
        .and_then(|v| v.as_str())
        .ok_or("s3.bucket required")?
        .to_string();
    let region = config
        .get("region")
        .and_then(|v| v.as_str())
        .unwrap_or("us-east-1")
        .to_string();
    let endpoint = config
        .get("endpoint")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    let public_endpoint = config
        .get("public_endpoint")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let direct_upload = config
        .get("direct_upload")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let prefix = config
        .get("prefix")
        .and_then(|v| v.as_str())
        .unwrap_or("objects")
        .to_string();
    let addressing_style = match config
        .get("addressing_style")
        .and_then(|value| value.as_str())
        .unwrap_or("path")
    {
        "path" => S3AddressingStyle::Path,
        "virtual_host" => S3AddressingStyle::VirtualHost,
        other => return Err(format!("unknown S3 addressing_style `{other}`")),
    };
    let credential_mode = match config
        .get("credential_mode")
        .and_then(|value| value.as_str())
        .unwrap_or("ambient")
    {
        "ambient" => S3CredentialMode::Ambient,
        "static" => S3CredentialMode::Static,
        "assume_role" => S3CredentialMode::AssumeRole,
        other => return Err(format!("unknown S3 credential_mode `{other}`")),
    };
    let allow_http = config
        .get("allow_http")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let role_arn = config
        .get("role_arn")
        .and_then(Value::as_str)
        .map(str::to_string);
    Ok(forge_storage_s3::S3Config {
        bucket,
        region,
        endpoint,
        public_endpoint,
        direct_upload,
        prefix,
        addressing_style,
        allow_http,
        credential_mode,
        access_key_id,
        secret_access_key,
        session_token,
        role_arn,
        external_id,
    })
}

pub async fn build_s3_from_vault(
    store: &Arc<dyn ConnectionStore>,
    provider_key: &str,
    config: &Value,
) -> Result<(Arc<dyn ObjectStore>, ObjectBackendRef), String> {
    let access_key_id = store
        .secret(&ConnectionScope::Deployment, provider_key, "access_key_id")
        .await?;
    let secret_access_key = store
        .secret(
            &ConnectionScope::Deployment,
            provider_key,
            "secret_access_key",
        )
        .await?;
    let session_token = store
        .secret(&ConnectionScope::Deployment, provider_key, "session_token")
        .await?;
    let external_id = store
        .secret(&ConnectionScope::Deployment, provider_key, "external_id")
        .await?;
    let s3 = s3_config_from_values(
        config,
        access_key_id,
        secret_access_key,
        session_token,
        external_id,
    )?;
    let backend = S3ObjectStore::fingerprint(&s3);
    let store = S3ObjectStore::connect(s3).map_err(|error| error.to_string())?;
    Ok((
        Arc::new(store),
        ObjectBackendRef {
            provider: provider_key.to_string(),
            fingerprint: backend,
        },
    ))
}

pub fn build_local_from_defaults(
    root: &Path,
) -> Result<(Arc<dyn ObjectStore>, ObjectBackendRef), String> {
    let store = LocalObjectStore::new(root.to_path_buf()).map_err(|error| error.to_string())?;
    let backend = store.backend_ref().clone();
    Ok((Arc::new(store), backend))
}

#[cfg(test)]
mod tests {
    use super::s3_config_from_values;

    #[test]
    fn s3_config_reads_public_endpoint_and_direct_upload() {
        let cfg = serde_json::json!({
            "bucket": "b",
            "region": "r",
            "endpoint": "https://s3.example.com",
            "public_endpoint": "https://cdn.example.com",
            "direct_upload": false
        });
        let parsed = s3_config_from_values(&cfg, None, None, None, None).unwrap();
        assert_eq!(
            parsed.public_endpoint.as_deref(),
            Some("https://cdn.example.com")
        );
        assert!(!parsed.direct_upload);
    }
}
