//! Hot-swappable channel drivers driven by the integrations vault.

use crate::wiring::integration_drivers::{
    build_local_from_defaults, build_s3_from_vault, smtp_from_row,
};
use forge_contracts::storage::{ObjectKey, ObjectStore, ObjectStoreError};
use forge_kernel::HotSwap;
use forge_messaging_smtp::SmtpEmailTransport;
use forge_module_integrations::{empty_platform_secrets, ConnectionStore, IntegrationApply};
use forge_module_messaging::{DisabledSmsTransport, LogEmailTransport};
use forge_module_messaging_api::{EmailTransport, MsgFuture, SmsMessage, SmsTransport};
use forge_secret::SecretStore;
use forge_storage::ObjectStoreRegistry;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct StorageRuntimeDefaults {
    pub local_root: PathBuf,
    pub upload_signing_key: Vec<u8>,
}

/// Process-wide swappable drivers bound once into messaging/storage DI.
pub struct IntegrationsRuntime {
    pub store: Arc<dyn ConnectionStore>,
    pub email: Arc<HotSwap<dyn EmailTransport>>,
    pub sms: Arc<HotSwap<dyn SmsTransport>>,
    pub objects: Arc<ObjectStoreRegistry>,
    pub storage_defaults: StorageRuntimeDefaults,
    pub secrets: Arc<dyn SecretStore>,
}

impl IntegrationsRuntime {
    pub fn new(
        store: Arc<dyn ConnectionStore>,
        email: Arc<dyn EmailTransport>,
        sms: Arc<dyn SmsTransport>,
        storage_defaults: StorageRuntimeDefaults,
        objects: Arc<ObjectStoreRegistry>,
    ) -> Arc<Self> {
        Self::with_secrets(
            store,
            email,
            sms,
            storage_defaults,
            objects,
            empty_platform_secrets(),
        )
    }

    pub fn with_secrets(
        store: Arc<dyn ConnectionStore>,
        email: Arc<dyn EmailTransport>,
        sms: Arc<dyn SmsTransport>,
        storage_defaults: StorageRuntimeDefaults,
        objects: Arc<ObjectStoreRegistry>,
        secrets: Arc<dyn SecretStore>,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            email: HotSwap::shared(email),
            sms: HotSwap::shared(sms),
            objects,
            storage_defaults,
            secrets,
        })
    }

    pub fn email_facade(&self) -> Arc<dyn EmailTransport> {
        Arc::new(HotSwapEmail(self.email.clone()))
    }

    pub fn sms_facade(&self) -> Arc<dyn SmsTransport> {
        Arc::new(HotSwapSms(self.sms.clone()))
    }

    pub fn objects_facade(&self) -> Arc<dyn ObjectStore> {
        self.objects.facade()
    }

    pub fn object_registry(&self) -> Arc<ObjectStoreRegistry> {
        self.objects.clone()
    }

    pub async fn boot_apply_all(&self) -> Result<(), String> {
        self.ensure_default_storage_provider().await?;
        self.apply_all_storage_providers().await?;
        let keys = vec![
            "smtp".to_string(),
            "aliyun_sms".to_string(),
            "tencent_sms".to_string(),
        ];
        let mut failures = Vec::new();
        for key in keys {
            let exists = self.store.get(&key).await.ok().flatten().is_some();
            match self.apply_provider(&key).await {
                Ok(()) => {
                    if exists {
                        let _ = self.store.record_apply(&key, true, None).await;
                    }
                }
                Err(e) => {
                    tracing::error!(
                        provider = %key,
                        error = %e,
                        "integrations boot apply failed"
                    );
                    if exists {
                        let _ = self.store.record_apply(&key, false, Some(e.clone())).await;
                    }
                    failures.push(format!("{key}: {e}"));
                }
            }
        }
        if !failures.is_empty() {
            tracing::warn!(
                count = failures.len(),
                failures = ?failures,
                "integrations boot apply had failures (connections marked apply_error)"
            );
            Err(format!(
                "integrations boot apply failures: {}",
                failures.join("; ")
            ))
        } else {
            Ok(())
        }
    }

    pub async fn ensure_default_storage_provider(&self) -> Result<(), String> {
        let has_storage = self
            .store
            .list()
            .await?
            .iter()
            .any(|row| row.kind == "storage");
        if !has_storage {
            self.store
                .upsert(
                    "local",
                    "storage",
                    true,
                    serde_json::json!({}),
                    Default::default(),
                )
                .await?;
            tracing::info!("seeded default local storage provider");
        }
        Ok(())
    }

    pub async fn apply_all_storage_providers(&self) -> Result<(), String> {
        let rows = self.store.list().await?;
        let mut active_error = None;
        let mut any_registered = false;
        for row in rows.iter().filter(|row| row.kind == "storage") {
            match self.apply_storage_provider(row).await {
                Ok(()) => any_registered = true,
                Err(error) if row.enabled => {
                    active_error = Some(format!("{}: {error}", row.provider_key))
                }
                Err(error) => {
                    tracing::warn!(
                        provider = %row.provider_key,
                        error = %error,
                        "standby storage provider could not be registered"
                    );
                }
            }
        }
        if let Some(error) = active_error {
            return Err(error);
        }
        if !any_registered {
            return Err("no storage provider could be registered".into());
        }
        Ok(())
    }

    async fn apply_provider(&self, provider_key: &str) -> Result<(), String> {
        let Some(row) = self.store.get(provider_key).await? else {
            return Ok(());
        };
        if is_legacy_ai_provider(provider_key) {
            tracing::info!(
                provider = %provider_key,
                "ignoring legacy AI integrations card; use forge.module.ai"
            );
            return Ok(());
        }
        if row.kind == "storage" {
            return self.apply_storage_provider(&row).await;
        }
        if !row.enabled {
            match provider_key {
                "smtp" => self.email.replace(Arc::new(LogEmailTransport)),
                "aliyun_sms" | "tencent_sms" => {
                    self.sms.replace(Arc::new(DisabledSmsTransport::default()))
                }
                _ => {}
            }
            return Ok(());
        }
        match provider_key {
            "smtp" => {
                let cfg = smtp_from_row(&row.config_json, &self.store, provider_key).await?;
                let transport =
                    SmtpEmailTransport::shared(&cfg).map_err(|e| format!("smtp apply: {e}"))?;
                self.email.replace(transport);
            }
            "aliyun_sms" => {
                let driver = crate::wiring::providers::AliyunSmsTransport::from_vault(
                    &self.store,
                    provider_key,
                    &row.config_json,
                )
                .await?;
                self.sms.replace(Arc::new(driver));
            }
            "tencent_sms" => {
                let driver = crate::wiring::providers::TencentSmsTransport::from_vault(
                    &self.store,
                    provider_key,
                    &row.config_json,
                )
                .await?;
                self.sms.replace(Arc::new(driver));
            }
            _ => {}
        }
        Ok(())
    }

    async fn apply_storage_provider(
        &self,
        row: &forge_module_integrations::ConnectionRow,
    ) -> Result<(), String> {
        let (store, backend) = match row.provider_key.as_str() {
            "local" => build_local_from_defaults(
                &self.storage_defaults.local_root,
                &self.storage_defaults.upload_signing_key,
            )?,
            "s3" => build_s3_from_vault(&self.store, &row.provider_key, &row.config_json).await?,
            other => return Err(format!("unknown storage provider `{other}`")),
        };
        self.objects.register(backend.clone(), store);
        if row.enabled {
            self.objects
                .activate(backend)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

fn is_legacy_ai_provider(provider_key: &str) -> bool {
    provider_key == "openai_compat" || provider_key.starts_with("ai.")
}

#[async_trait::async_trait]
impl IntegrationApply for IntegrationsRuntime {
    async fn after_save(&self, provider_key: &str) -> Result<(), String> {
        self.apply_provider(provider_key).await
    }

    async fn probe(&self, provider_key: &str, target: Option<&str>) -> Result<(), String> {
        if is_legacy_ai_provider(provider_key) {
            return Err(format!(
                "AI model credentials moved to forge.module.ai; use AI Admin (not `{provider_key}`)"
            ));
        }
        match provider_key {
            "smtp" => {
                let to = target
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "target email required for SMTP probe".to_string())?;
                let email = self.email.get();
                email
                    .send(to, "Forge SMTP probe", "ok")
                    .await
                    .map_err(|e| e.to_string())
            }
            "aliyun_sms" | "tencent_sms" => {
                let to = target
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "target phone required for SMS probe".to_string())?;
                let sms = self.sms.get();
                sms.send_message(&SmsMessage::plain(to, "forge-probe"))
                    .await
                    .map_err(|e| e.to_string())
            }
            "local" | "s3" => {
                let active = self.objects.active().map_err(|error| error.to_string())?;
                if active.backend.provider != provider_key {
                    return Err(format!("storage provider `{provider_key}` is not active"));
                }
                let key = ObjectKey::generate("probe", "txt");
                match active.store.head(&key).await {
                    Ok(_) | Err(ObjectStoreError::NotFound(_)) => Ok(()),
                    Err(e) => Err(e.to_string()),
                }
            }
            "wechat_pay" => {
                let row = self
                    .store
                    .get(provider_key)
                    .await?
                    .ok_or_else(|| format!("{provider_key} not saved"))?;
                if !row.enabled {
                    return Err(format!("{provider_key} disabled"));
                }
                let _ = self
                    .store
                    .secret("wechat_pay", "platform_public_key")
                    .await?
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "wechat_pay.platform_public_key unset".to_string())?;
                Ok(())
            }
            "alipay" => {
                let row = self
                    .store
                    .get(provider_key)
                    .await?
                    .ok_or_else(|| format!("{provider_key} not saved"))?;
                if !row.enabled {
                    return Err(format!("{provider_key} disabled"));
                }
                let _ = self
                    .store
                    .secret("alipay", "alipay_public_key")
                    .await?
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "alipay.alipay_public_key unset".to_string())?;
                Ok(())
            }
            "oidc" | "wechat_oa" | "wechat_mnp" | "wechat_open" => {
                let row = self
                    .store
                    .get(provider_key)
                    .await?
                    .ok_or_else(|| format!("{provider_key} not saved"))?;
                if !row.enabled {
                    return Err(format!("{provider_key} disabled"));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

struct HotSwapEmail(Arc<HotSwap<dyn EmailTransport>>);

impl EmailTransport for HotSwapEmail {
    fn send<'a>(&'a self, to: &'a str, subject: &'a str, body: &'a str) -> MsgFuture<'a, ()> {
        let driver = self.0.get();
        Box::pin(async move { driver.send(to, subject, body).await })
    }
}

struct HotSwapSms(Arc<HotSwap<dyn SmsTransport>>);

impl SmsTransport for HotSwapSms {
    fn send<'a>(&'a self, to: &'a str, body: &'a str) -> MsgFuture<'a, ()> {
        let driver = self.0.get();
        Box::pin(async move { driver.send(to, body).await })
    }

    fn enabled(&self) -> bool {
        self.0.get().enabled()
    }

    fn disabled_reason(&self) -> Option<&str> {
        if self.0.get().enabled() {
            None
        } else {
            Some("SMS channel disabled")
        }
    }

    fn send_message<'a>(&'a self, msg: &'a SmsMessage) -> MsgFuture<'a, ()> {
        let driver = self.0.get();
        Box::pin(async move { driver.send_message(msg).await })
    }
}
