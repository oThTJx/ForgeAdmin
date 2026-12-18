//! Storage provider registry lifecycle.

use crate::wiring::integration_drivers::{build_local_from_defaults, build_s3_from_vault};
use crate::wiring::integrations_runtime::IntegrationsRuntime;
use forge_contracts::storage::{ObjectKey, ObjectStore, ObjectStoreError};
use forge_module_integrations::ConnectionScope;
use forge_storage::ObjectStoreRegistry;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct StorageRuntimeDefaults {
    pub local_root: PathBuf,
    pub upload_signing_key: Vec<u8>,
}

impl IntegrationsRuntime {
    pub fn objects_facade(&self) -> Arc<dyn ObjectStore> {
        self.objects.facade()
    }

    pub fn object_registry(&self) -> Arc<ObjectStoreRegistry> {
        self.objects.clone()
    }

    pub async fn ensure_default_storage_provider(&self) -> Result<(), String> {
        let has_storage = self
            .store
            .list(&ConnectionScope::Deployment)
            .await?
            .iter()
            .any(|row| row.kind == "storage");
        if !has_storage {
            self.store
                .upsert(
                    &ConnectionScope::Deployment,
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
        let mut rows = self
            .store
            .list(&ConnectionScope::Deployment)
            .await?
            .into_iter()
            .filter(|row| row.kind == "storage")
            .collect::<Vec<_>>();
        rows.sort_by_key(|row| !row.enabled);
        let mut active_error = None;
        let mut any_registered = false;
        for row in &rows {
            match self.apply_storage_provider(row).await {
                Ok(()) => any_registered = true,
                Err(error) if row.enabled => {
                    active_error = Some(format!("{}: {error}", row.provider_key));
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

    pub(crate) async fn apply_storage_provider(
        &self,
        row: &forge_module_integrations::ConnectionRow,
    ) -> Result<(), String> {
        let (store, backend) = match row.provider_key.as_str() {
            "local" => build_local_from_defaults(&self.storage_defaults.local_root)?,
            "s3" => build_s3_from_vault(&self.store, &row.provider_key, &row.config_json).await?,
            other => return Err(format!("unknown storage provider `{other}`")),
        };
        if row.enabled {
            let probe = ObjectKey::generate("probe", "txt");
            match store.head(&probe).await {
                Ok(_) | Err(ObjectStoreError::NotFound(_)) => {}
                Err(error) => return Err(format!("storage probe failed: {error}")),
            }
        }
        self.objects.register(backend.clone(), store);
        if row.enabled {
            self.objects
                .activate(backend)
                .map_err(|error| error.to_string())?;
        } else if self
            .objects
            .active()
            .is_ok_and(|active| active.backend.provider == row.provider_key)
        {
            let fallback = self
                .store
                .list(&ConnectionScope::Deployment)
                .await?
                .into_iter()
                .find(|candidate| {
                    candidate.kind == "storage"
                        && candidate.enabled
                        && candidate.provider_key != row.provider_key
                });
            let Some(fallback) = fallback else {
                return Err(format!(
                    "cannot disable active storage provider `{}` without an enabled fallback",
                    row.provider_key
                ));
            };
            Box::pin(self.apply_storage_provider(&fallback)).await?;
        }
        Ok(())
    }
}
