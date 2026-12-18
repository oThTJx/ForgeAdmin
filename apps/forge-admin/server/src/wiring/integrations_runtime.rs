//! Hot-swappable channel drivers driven by the integrations vault.

use crate::wiring::integration_drivers::smtp_from_row;
use crate::wiring::providers::{aliyun_sms_from_vault, tencent_sms_from_vault};
use crate::wiring::verification_delivery::DisabledVerificationDelivery;
use forge_contracts::storage::{ObjectKey, ObjectStoreError};
use forge_kernel::HotSwap;
use forge_messaging_smtp::SmtpEmailTransport;
use forge_module_integrations::{
    empty_platform_secrets, ConnectionScope, ConnectionStore, IntegrationApply,
};
use forge_module_messaging::{DisabledSmsTransport, LogEmailTransport};
use forge_module_messaging_api::{
    EmailTransport, SmsMessage, SmsTransport, TemplateCatalog, VerificationChannel,
    VerificationDelivery, VerificationDeliveryReceipt, VerificationFuture, VerificationRequest,
};
use forge_secret::SecretStore;
use forge_storage::ObjectStoreRegistry;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub use crate::wiring::storage_runtime::StorageRuntimeDefaults;

/// Process-wide swappable drivers bound once into messaging/storage DI.
pub struct IntegrationsRuntime {
    pub store: Arc<dyn ConnectionStore>,
    pub email: Arc<HotSwap<dyn EmailTransport>>,
    pub sms: Arc<HotSwap<dyn SmsTransport>>,
    pub email_verification: Arc<HotSwap<dyn VerificationDelivery>>,
    pub sms_verification: Arc<HotSwap<dyn VerificationDelivery>>,
    pub objects: Arc<ObjectStoreRegistry>,
    pub storage_defaults: StorageRuntimeDefaults,
    pub secrets: Arc<dyn SecretStore>,
    pub templates: Arc<dyn TemplateCatalog>,
}

impl IntegrationsRuntime {
    pub fn new(
        store: Arc<dyn ConnectionStore>,
        email: Arc<dyn EmailTransport>,
        sms: Arc<dyn SmsTransport>,
        storage_defaults: StorageRuntimeDefaults,
        objects: Arc<ObjectStoreRegistry>,
        templates: Arc<dyn TemplateCatalog>,
    ) -> Arc<Self> {
        Self::with_secrets(
            store,
            email,
            sms,
            storage_defaults,
            objects,
            empty_platform_secrets(),
            templates,
        )
    }

    pub fn with_secrets(
        store: Arc<dyn ConnectionStore>,
        email: Arc<dyn EmailTransport>,
        sms: Arc<dyn SmsTransport>,
        storage_defaults: StorageRuntimeDefaults,
        objects: Arc<ObjectStoreRegistry>,
        secrets: Arc<dyn SecretStore>,
        templates: Arc<dyn TemplateCatalog>,
    ) -> Arc<Self> {
        Self::with_verification_secrets(
            store,
            email,
            sms,
            Arc::new(DisabledVerificationDelivery::new(
                VerificationChannel::Email,
                "SMTP verification delivery is not configured",
            )),
            Arc::new(DisabledVerificationDelivery::new(
                VerificationChannel::Sms,
                "SMS verification delivery is not configured",
            )),
            storage_defaults,
            objects,
            secrets,
            templates,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_verification_secrets(
        store: Arc<dyn ConnectionStore>,
        email: Arc<dyn EmailTransport>,
        sms: Arc<dyn SmsTransport>,
        email_verification: Arc<dyn VerificationDelivery>,
        sms_verification: Arc<dyn VerificationDelivery>,
        storage_defaults: StorageRuntimeDefaults,
        objects: Arc<ObjectStoreRegistry>,
        secrets: Arc<dyn SecretStore>,
        templates: Arc<dyn TemplateCatalog>,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            email: HotSwap::shared(email),
            sms: HotSwap::shared(sms),
            email_verification: HotSwap::shared(email_verification),
            sms_verification: HotSwap::shared(sms_verification),
            objects,
            storage_defaults,
            secrets,
            templates,
        })
    }

    pub fn email_facade(&self) -> Arc<dyn EmailTransport> {
        Arc::new(HotSwapEmail(self.email.clone()))
    }

    pub fn sms_facade(&self) -> Arc<dyn SmsTransport> {
        Arc::new(HotSwapSms(self.sms.clone()))
    }

    pub fn email_verification_facade(&self) -> Arc<dyn VerificationDelivery> {
        Arc::new(HotSwapVerification {
            channel: VerificationChannel::Email,
            driver: self.email_verification.clone(),
        })
    }

    pub fn sms_verification_facade(&self) -> Arc<dyn VerificationDelivery> {
        Arc::new(HotSwapVerification {
            channel: VerificationChannel::Sms,
            driver: self.sms_verification.clone(),
        })
    }

    pub async fn boot_apply_all(&self) -> Result<(), String> {
        self.ensure_default_storage_provider().await?;
        self.apply_all_storage_providers().await?;
        let mut failures = Vec::new();
        for key in ["smtp", "aliyun_sms", "tencent_sms"] {
            let exists = self
                .store
                .get(&ConnectionScope::Deployment, key)
                .await
                .ok()
                .flatten()
                .is_some();
            match self.apply_provider(key).await {
                Ok(()) => {
                    if exists {
                        let _ = self
                            .store
                            .record_apply(&ConnectionScope::Deployment, key, true, None)
                            .await;
                    }
                }
                Err(error) => {
                    tracing::error!(
                        provider = %key,
                        error = %error,
                        "integrations boot apply failed"
                    );
                    if exists {
                        let _ = self
                            .store
                            .record_apply(
                                &ConnectionScope::Deployment,
                                key,
                                false,
                                Some(error.clone()),
                            )
                            .await;
                    }
                    failures.push(format!("{key}: {error}"));
                }
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "integrations boot apply failures: {}",
                failures.join("; ")
            ))
        }
    }

    async fn apply_provider(&self, provider_key: &str) -> Result<(), String> {
        let Some(row) = self
            .store
            .get(&ConnectionScope::Deployment, provider_key)
            .await?
        else {
            return Ok(());
        };

        if row.kind == "storage" {
            return self.apply_storage_provider(&row).await;
        }
        if !row.enabled {
            match provider_key {
                "smtp" => {
                    self.email.replace(Arc::new(LogEmailTransport));
                    self.email_verification
                        .replace(Arc::new(DisabledVerificationDelivery::new(
                            VerificationChannel::Email,
                            "SMTP verification delivery is disabled",
                        )));
                }
                "aliyun_sms" | "tencent_sms" => {
                    self.sms.replace(Arc::new(DisabledSmsTransport::default()));
                    self.sms_verification
                        .replace(Arc::new(DisabledVerificationDelivery::new(
                            VerificationChannel::Sms,
                            "SMS verification delivery is disabled",
                        )));
                }
                _ => {}
            }
            return Ok(());
        }
        match provider_key {
            "smtp" => {
                let config = smtp_from_row(&row.config_json, &self.store, provider_key).await?;
                let transport = SmtpEmailTransport::shared(&config, self.templates.clone())
                    .map_err(|error| format!("smtp apply: {error}"))?;
                self.email.replace(transport.clone());
                self.email_verification.replace(transport);
            }
            "aliyun_sms" => {
                let driver = Arc::new(
                    aliyun_sms_from_vault(&self.store, provider_key, &row.config_json).await?,
                );
                self.sms_verification.replace(driver.clone());
                self.sms.replace(driver);
            }
            "tencent_sms" => {
                let driver = Arc::new(
                    tencent_sms_from_vault(&self.store, provider_key, &row.config_json).await?,
                );
                self.sms_verification.replace(driver.clone());
                self.sms.replace(driver);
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
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| "target email required for SMTP probe".to_string())?;
                let email = self.email_verification.get();
                email
                    .send(&VerificationRequest {
                        channel: VerificationChannel::Email,
                        tenant_id: forge_kernel::core::SINGLE_TENANT_ID.to_string(),
                        challenge_key: probe_key(),
                        destination: to.to_string(),
                        code: "000000".into(),
                        expires_in_secs: 300,
                        locale: forge_module_messaging_api::MessageLocale::default(),
                    })
                    .await
                    .map(|_| ())
                    .map_err(|error| error.to_string())
            }
            "aliyun_sms" | "tencent_sms" => {
                let to = target
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| "target phone required for SMS probe".to_string())?;
                let sms = self.sms_verification.get();
                sms.send(&VerificationRequest {
                    channel: VerificationChannel::Sms,
                    tenant_id: forge_kernel::core::SINGLE_TENANT_ID.to_string(),
                    challenge_key: probe_key(),
                    destination: to.to_string(),
                    code: "000000".into(),
                    expires_in_secs: 300,
                    locale: forge_module_messaging_api::MessageLocale::default(),
                })
                .await
                .map(|_| ())
                .map_err(|error| error.to_string())
            }
            "local" | "s3" => {
                let active = self.objects.active().map_err(|error| error.to_string())?;
                if active.backend.provider != provider_key {
                    return Err(format!("storage provider `{provider_key}` is not active"));
                }
                let key = ObjectKey::generate("probe", "txt");
                match active.store.head(&key).await {
                    Ok(_) | Err(ObjectStoreError::NotFound(_)) => Ok(()),
                    Err(error) => Err(error.to_string()),
                }
            }
            "oidc" | "wechat_oa" | "wechat_mnp" | "wechat_open" => {
                let row = self
                    .store
                    .get(&ConnectionScope::Deployment, provider_key)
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

fn probe_key() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("provider-probe:{now}")
}

struct HotSwapEmail(Arc<HotSwap<dyn EmailTransport>>);

impl EmailTransport for HotSwapEmail {
    fn sender(&self) -> forge_module_messaging_api::SenderInfo {
        self.0.get().sender()
    }

    fn send<'a>(
        &'a self,
        message: &'a forge_module_messaging_api::EmailMessage,
    ) -> forge_module_messaging_api::SendFuture<'a, forge_module_messaging_api::DeliveryReceipt>
    {
        let driver = self.0.get();
        Box::pin(async move { driver.send(message).await })
    }
}

struct HotSwapSms(Arc<HotSwap<dyn SmsTransport>>);

impl SmsTransport for HotSwapSms {
    fn sender(&self) -> forge_module_messaging_api::SenderInfo {
        self.0.get().sender()
    }

    fn send_message<'a>(
        &'a self,
        msg: &'a SmsMessage,
    ) -> forge_module_messaging_api::SendFuture<'a, forge_module_messaging_api::DeliveryReceipt>
    {
        let driver = self.0.get();
        Box::pin(async move { driver.send_message(msg).await })
    }
}

struct HotSwapVerification {
    channel: VerificationChannel,
    driver: Arc<HotSwap<dyn VerificationDelivery>>,
}

impl VerificationDelivery for HotSwapVerification {
    fn channel(&self) -> VerificationChannel {
        self.channel
    }

    fn select_mode<'a>(
        &'a self,
        destination: &'a str,
    ) -> VerificationFuture<'a, forge_module_messaging_api::VerificationDeliveryMode> {
        let driver = self.driver.get();
        Box::pin(async move { driver.select_mode(destination).await })
    }

    fn send<'a>(
        &'a self,
        request: &'a VerificationRequest,
    ) -> VerificationFuture<'a, VerificationDeliveryReceipt> {
        let driver = self.driver.get();
        Box::pin(async move { driver.send(request).await })
    }
}
