use super::*;
use crate::catalog::*;

impl ConfigStore for PgCatalog {
    fn config_revision(&self) -> u64 {
        self.config_revision.load(Ordering::Relaxed)
    }
    fn invalidate_config_cache(&self) {
        self.config_revision.fetch_add(1, Ordering::Relaxed);
    }
}
