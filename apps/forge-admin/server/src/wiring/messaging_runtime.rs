//! Host-owned messaging catalog / policy holders (outbound pipeline).

use crate::config::validate_secret;
use forge_data_postgres::PgDatabase;
use forge_module_messaging::{
    MemoryPreferenceStore, MessagingPolicy, OptoutStore, PgPreferenceStore, PgTemplateStore,
    PreferenceStore, TemplateService, TemplateStore, UnsubscribeSigner,
};
use forge_module_messaging_api::TemplateCatalog;
use std::sync::Arc;

/// Shared outbound messaging services built once for the host process.
#[derive(Clone)]
pub struct MessagingRuntime {
    pub templates: Arc<dyn TemplateCatalog>,
    pub template_store: Arc<dyn TemplateStore>,
    pub policy: Option<Arc<MessagingPolicy>>,
    pub optouts: Arc<dyn OptoutStore>,
    pub preferences: Arc<dyn PreferenceStore>,
    pub signer: Option<Arc<UnsubscribeSigner>>,
}

impl MessagingRuntime {
    pub fn new(
        db: &PgDatabase,
        signer: Option<Arc<UnsubscribeSigner>>,
        optouts: Arc<dyn OptoutStore>,
    ) -> Self {
        let store: Arc<dyn TemplateStore> = Arc::new(PgTemplateStore::new(db.clone()));
        let service = Arc::new(TemplateService::new(store.clone()));
        let preferences: Arc<dyn PreferenceStore> = Arc::new(PgPreferenceStore::new(db.clone()));
        Self {
            templates: service,
            template_store: store,
            policy: Some(Arc::new(
                MessagingPolicy::new(signer.clone(), optouts.clone())
                    .with_preferences(preferences.clone()),
            )),
            optouts,
            preferences,
            signer,
        }
    }

    pub fn seeded_memory() -> Self {
        let service = Arc::new(TemplateService::seeded_memory());
        let optouts: Arc<dyn OptoutStore> =
            Arc::new(forge_module_messaging::MemoryOptoutStore::new());
        let preferences: Arc<dyn PreferenceStore> = Arc::new(MemoryPreferenceStore::new());
        Self {
            template_store: service.store().clone(),
            templates: service,
            policy: Some(Arc::new(
                MessagingPolicy::new(None, optouts.clone()).with_preferences(preferences.clone()),
            )),
            optouts,
            preferences,
            signer: None,
        }
    }
}

/// Resolve unsubscribe signer from env.
///
/// - Both key + public URL → live signer.
/// - Loopback with either missing → ephemeral signer + warning (dev only).
/// - Non-loopback with either missing → `None` (marketing email stays unavailable;
///   publish / capability fail closed via `require_signer_for_marketing`).
pub fn resolve_unsubscribe_signer(
    key: Option<&str>,
    public_url: Option<&str>,
    loopback: bool,
) -> Result<Option<Arc<UnsubscribeSigner>>, String> {
    let key_raw = key.map(str::trim).filter(|s| !s.is_empty());
    let url_raw = public_url.map(str::trim).filter(|s| !s.is_empty());
    match (key_raw, url_raw) {
        (Some(secret), Some(url)) => {
            validate_secret(secret, "FORGE_MESSAGING_UNSUBSCRIBE_KEY", 32)?;
            let key = UnsubscribeSigner::key_from_secret(secret.as_bytes());
            Ok(Some(Arc::new(UnsubscribeSigner::new(key, url.to_string()))))
        }
        _ if loopback => {
            tracing::warn!(
                "FORGE_MESSAGING_UNSUBSCRIBE_KEY / FORGE_PUBLIC_URL unset; using ephemeral loopback signer (dev only)"
            );
            let key = UnsubscribeSigner::key_from_secret(b"forge-dev-unsubscribe-key");
            let url = url_raw.unwrap_or("http://127.0.0.1").to_string();
            Ok(Some(Arc::new(UnsubscribeSigner::new(key, url))))
        }
        _ => {
            tracing::warn!(
                "FORGE_MESSAGING_UNSUBSCRIBE_KEY / FORGE_PUBLIC_URL unset; marketing email disabled until both are set"
            );
            Ok(None)
        }
    }
}
