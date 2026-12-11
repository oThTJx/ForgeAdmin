//! Host-owned messaging catalog / policy holders (outbound pipeline).

use forge_data_postgres::PgDatabase;
use forge_module_messaging::{PgTemplateStore, TemplateService};
use forge_module_messaging_api::TemplateCatalog;
use std::sync::Arc;

/// Shared outbound messaging services built once for the host process.
#[derive(Clone)]
pub struct MessagingRuntime {
    pub templates: Arc<dyn TemplateCatalog>,
}

impl MessagingRuntime {
    pub fn new(db: &PgDatabase) -> Self {
        let store = Arc::new(PgTemplateStore::new(db.clone()));
        Self {
            templates: Arc::new(TemplateService::new(store)),
        }
    }

    pub fn seeded_memory() -> Self {
        Self {
            templates: Arc::new(TemplateService::seeded_memory()),
        }
    }
}
