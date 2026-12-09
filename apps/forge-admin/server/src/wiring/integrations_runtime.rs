//! Hot-swappable channel drivers driven by the integrations vault.

use crate::wiring::integration_drivers::{
    ai_vault_snapshot, ai_vault_snapshot_for, build_s3_from_vault, probe_ai_vault, smtp_from_row,
};
use forge_contracts::storage::{
    ObjectKey, ObjectMetadata, ObjectStore, ObjectStoreError, ObjectStoreFuture, PutObject,
    SignDownloadRequest, SignUploadRequest, SignedDownload, SignedUpload,
};
use forge_kernel::HotSwap;
use forge_messaging_smtp::SmtpEmailTransport;
use forge_module_integrations::{
    empty_ai_vault, empty_platform_secrets, ConnectionStore, IntegrationApply, SharedAiVault,
};
use forge_module_messaging::{DisabledSmsTransport, LogEmailTransport};
use forge_module_messaging_api::{EmailTransport, MsgFuture, SmsMessage, SmsTransport};
use forge_secret::SecretStore;
use std::sync::Arc;

/// Process-wide swappable drivers bound once into messaging/storage DI.
pub struct IntegrationsRuntime {
    pub store: Arc<dyn ConnectionStore>,
    pub email: Arc<HotSwap<dyn EmailTransport>>,
    pub sms: Arc<HotSwap<dyn SmsTransport>>,
    pub objects: Arc<HotSwap<dyn ObjectStore>>,
    pub ai_vault: SharedAiVault,
    pub secrets: Arc<dyn SecretStore>,
}

impl IntegrationsRuntime {
    pub fn new(
        store: Arc<dyn ConnectionStore>,
        email: Arc<dyn EmailTransport>,
        sms: Arc<dyn SmsTransport>,
        objects: Arc<dyn ObjectStore>,
    ) -> Arc<Self> {
        Self::with_ai_vault(store, email, sms, objects, empty_ai_vault())
    }

    pub fn with_ai_vault(
        store: Arc<dyn ConnectionStore>,
        email: Arc<dyn EmailTransport>,
        sms: Arc<dyn SmsTransport>,
        objects: Arc<dyn ObjectStore>,
        ai_vault: SharedAiVault,
    ) -> Arc<Self> {
        Self::with_ai_vault_and_secrets(
            store,
            email,
            sms,
            objects,
            ai_vault,
            empty_platform_secrets(),
        )
    }

    pub fn with_ai_vault_and_secrets(
        store: Arc<dyn ConnectionStore>,
        email: Arc<dyn EmailTransport>,
        sms: Arc<dyn SmsTransport>,
        objects: Arc<dyn ObjectStore>,
        ai_vault: SharedAiVault,
        secrets: Arc<dyn SecretStore>,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            email: HotSwap::shared(email),
            sms: HotSwap::shared(sms),
            objects: HotSwap::shared(objects),
            ai_vault,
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
        Arc::new(HotSwapObjects(self.objects.clone()))
    }

    pub async fn boot_apply_all(&self) -> Result<(), String> {
        let mut keys = vec![
            "smtp".to_string(),
            "aliyun_sms".to_string(),
            "tencent_sms".to_string(),
            "s3".to_string(),
            "openai_compat".to_string(),
        ];
        if let Ok(rows) = self.store.list().await {
            for row in rows {
                if row.provider_key.starts_with("ai.")
                    && !keys.iter().any(|k| k == &row.provider_key)
                {
                    keys.push(row.provider_key);
                }
            }
        }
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

    async fn apply_provider(&self, provider_key: &str) -> Result<(), String> {
        let Some(row) = self.store.get(provider_key).await? else {
            return Ok(());
        };
        if !row.enabled {
            match provider_key {
                "smtp" => self.email.replace(Arc::new(LogEmailTransport)),
                "aliyun_sms" | "tencent_sms" => {
                    self.sms.replace(Arc::new(DisabledSmsTransport::default()))
                }
                "openai_compat" => {
                    let mut state = (*self.ai_vault.get()).clone();
                    state.remove("openai");
                    self.ai_vault.replace(Arc::new(state));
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
            "s3" => {
                let store =
                    build_s3_from_vault(&self.store, provider_key, &row.config_json).await?;
                self.objects.replace(store);
            }
            "openai_compat" => {
                let snap = ai_vault_snapshot(&self.store, &row.config_json).await?;
                let mut state = (*self.ai_vault.get()).clone();
                // Legacy single vault card maps onto the default `openai` provider name.
                state.insert("openai", snap);
                self.ai_vault.replace(Arc::new(state));
            }
            key if key.starts_with("ai.") => {
                let name = key.trim_start_matches("ai.");
                if name.is_empty() {
                    return Ok(());
                }
                let snap = ai_vault_snapshot_for(&self.store, key, &row.config_json).await?;
                let mut state = (*self.ai_vault.get()).clone();
                state.insert(name, snap);
                self.ai_vault.replace(Arc::new(state));
            }
            _ => {}
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl IntegrationApply for IntegrationsRuntime {
    async fn after_save(&self, provider_key: &str) -> Result<(), String> {
        self.apply_provider(provider_key).await
    }

    async fn probe(&self, provider_key: &str, target: Option<&str>) -> Result<(), String> {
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
            "s3" => {
                let objects = self.objects.get();
                // Head a synthetic key; NotFound still proves the driver answered.
                let key = ObjectKey::generate("probe", "txt");
                match objects.head(&key).await {
                    Ok(_) | Err(ObjectStoreError::NotFound(_)) => Ok(()),
                    Err(e) => Err(e.to_string()),
                }
            }
            "openai_compat" => probe_ai_vault(&self.store, "openai_compat").await,
            key if key.starts_with("ai.") => probe_ai_vault(&self.store, key).await,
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
        // Hot-swap indirection: surface a stable reason when the current driver is off.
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

struct HotSwapObjects(Arc<HotSwap<dyn ObjectStore>>);

impl ObjectStore for HotSwapObjects {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        let driver = self.0.get();
        Box::pin(async move { driver.put(object).await })
    }

    fn get_bytes<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, Vec<u8>> {
        let driver = self.0.get();
        Box::pin(async move { driver.get_bytes(key).await })
    }

    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
        let driver = self.0.get();
        Box::pin(async move { driver.head(key).await })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()> {
        let driver = self.0.get();
        Box::pin(async move { driver.delete(key).await })
    }

    fn sign_upload<'a>(&'a self, req: SignUploadRequest) -> ObjectStoreFuture<'a, SignedUpload> {
        let driver = self.0.get();
        Box::pin(async move { driver.sign_upload(req).await })
    }

    fn sign_download<'a>(
        &'a self,
        req: SignDownloadRequest,
    ) -> ObjectStoreFuture<'a, SignedDownload> {
        let driver = self.0.get();
        Box::pin(async move { driver.sign_download(req).await })
    }
}
