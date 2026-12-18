//! Host adapter that validates tenant-create attachments against deployment files.

use forge_module_storage::SharedStorage;

struct StorageTenantAttachments {
    storage: SharedStorage,
}

impl forge_module_system::routes::TenantAttachmentValidator for StorageTenantAttachments {
    fn validate<'a>(
        &'a self,
        actor: &'a forge_auth::CurrentUser,
        file_ids: &'a [String],
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>,
    > {
        Box::pin(async move {
            use forge_module_storage::FileDataScope;
            let store = self.storage.store().clone();
            let all = forge_auth::has_permission(actor, "storage.access.all");
            for id in file_ids {
                let Some(file) = store.get(id.clone()).await.map_err(|e| format!("{e:?}"))? else {
                    return Err("attachment_not_found".into());
                };
                if file.deleted_at_unix.is_some()
                    || file.data_scope != FileDataScope::Deployment
                {
                    return Err("attachment_forbidden".into());
                }
                if !all && file.uploaded_by.as_deref() != Some(actor.user.id.as_str()) {
                    return Err("attachment_forbidden".into());
                }
            }
            Ok(())
        })
    }
}

struct DenyTenantAttachments;
impl forge_module_system::routes::TenantAttachmentValidator for DenyTenantAttachments {
    fn validate<'a>(
        &'a self,
        _actor: &'a forge_auth::CurrentUser,
        file_ids: &'a [String],
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>,
    > {
        Box::pin(async move {
            if file_ids.is_empty() {
                Ok(())
            } else {
                Err("attachment storage unavailable".into())
            }
        })
    }
}

pub fn shared(storage: Option<SharedStorage>) -> forge_module_system::routes::SharedTenantAttachments {
    match storage {
        Some(storage) => std::sync::Arc::new(StorageTenantAttachments { storage }),
        None => std::sync::Arc::new(DenyTenantAttachments),
    }
}

