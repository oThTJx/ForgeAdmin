//! Vault → driver construction for HotSwap apply (kept out of IntegrationsRuntime).

use forge_contracts::storage::ObjectStore;
use forge_messaging_smtp::{SmtpConfig, SmtpTls};
use forge_module_integrations::ConnectionStore;
use serde_json::Value;
use std::sync::Arc;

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
    let password = store.secret(provider_key, "password").await?;
    Ok(SmtpConfig {
        host,
        port,
        username,
        password,
        from,
        tls,
    })
}

pub async fn build_s3_from_vault(
    store: &Arc<dyn ConnectionStore>,
    provider_key: &str,
    config: &Value,
) -> Result<Arc<dyn ObjectStore>, String> {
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
    let prefix = config
        .get("prefix")
        .and_then(|v| v.as_str())
        .unwrap_or("objects")
        .to_string();
    let public_base = config
        .get("public_base")
        .and_then(|v| v.as_str())
        .unwrap_or("https://s3.example")
        .to_string();
    let signing = store
        .secret(provider_key, "signing_key")
        .await?
        .unwrap_or_else(|| "dev-only-signing-key".into());
    let s3 = forge_storage_s3::S3Config {
        bucket,
        region,
        endpoint,
        prefix,
        signing_key: signing.into_bytes(),
        public_base_url: public_base,
    };
    let ak = store
        .secret(provider_key, "access_key")
        .await?
        .ok_or("s3.access_key required")?;
    let sk = store
        .secret(provider_key, "secret_key")
        .await?
        .ok_or("s3.secret_key required")?;
    #[cfg(feature = "storage-s3")]
    {
        let live = forge_storage_s3::S3ObjectStore::connect_static(s3, ak, sk)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Arc::new(live))
    }
    #[cfg(not(feature = "storage-s3"))]
    {
        let _ = (ak, sk);
        // Without `storage-s3`/live SDK, keep a deterministic fake backend so Admin
        // save/test still exercises the HotSwap path.
        Ok(Arc::new(forge_storage_s3::S3ObjectStore::fake(s3)))
    }
}
