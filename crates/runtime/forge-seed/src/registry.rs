use crate::error::SeedError;
use crate::runner::{SeedFuture, SeedLedger, Seeder};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Ordered registry of named seeders. Sort key is `(order, id)`.
#[derive(Default)]
pub struct SeedRegistry {
    by_id: BTreeMap<&'static str, Arc<dyn Seeder>>,
}

impl SeedRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, seeder: Arc<dyn Seeder>) -> Result<(), SeedError> {
        let id = seeder.id();
        if self.by_id.contains_key(id) {
            return Err(SeedError::DuplicateId(id.to_string()));
        }
        self.by_id.insert(id, seeder);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Arc<dyn Seeder>> {
        self.by_id.get(id)
    }

    pub fn ordered(&self) -> Vec<Arc<dyn Seeder>> {
        let mut items: Vec<_> = self.by_id.values().cloned().collect();
        items.sort_by(|a, b| a.order().cmp(&b.order()).then_with(|| a.id().cmp(b.id())));
        items
    }

    pub fn pending<'a>(
        &'a self,
        ledger: &'a dyn SeedLedger,
    ) -> SeedFuture<'a, Vec<String>> {
        Box::pin(async move {
            let mut out = Vec::new();
            for seeder in self.ordered() {
                match ledger.get(seeder.id()).await? {
                    Some((version, checksum))
                        if version == seeder.version() && checksum == seeder.checksum() => {}
                    _ => out.push(seeder.id().to_string()),
                }
            }
            Ok(out)
        })
    }
}

use crate::runner::{SeedContext, SeedReport};

/// Helper for hosts constructing a fixed report.
pub fn report(inserted: u64, updated: u64) -> SeedReport {
    SeedReport { inserted, updated }
}

/// Empty context constructor used by hosts that already built a DI container.
pub fn context(container: forge_kernel::di::Container) -> SeedContext {
    SeedContext { container }
}
