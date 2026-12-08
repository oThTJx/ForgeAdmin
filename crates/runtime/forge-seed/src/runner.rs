use crate::error::{SeedError, SeedResult};
use crate::registry::SeedRegistry;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub type SeedFuture<'a, T> = Pin<Box<dyn Future<Output = SeedResult<T>> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedReport {
    pub inserted: u64,
    pub updated: u64,
}

pub trait Seeder: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> u64;
    fn order(&self) -> i32;
    fn checksum(&self) -> &str;
    fn run<'a>(&'a self, ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport>;
}

/// Host-provided seed context. Product seeders carry deps by value on the
/// seeder structs; this remains for the `Seeder` trait shape.
#[derive(Clone, Default)]
pub struct SeedContext {}

pub trait SeedLedger: Send + Sync {
    fn get(&self, id: &str) -> SeedFuture<'_, Option<(u64, String)>>;
    fn record(&self, id: &str, version: u64, checksum: &str) -> SeedFuture<'_, ()>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeedRunOutcome {
    Applied(SeedReport),
    AlreadyApplied,
    Skipped { reason: String },
}

/// In-memory ledger for unit tests.
#[derive(Default, Clone)]
pub struct MemorySeedLedger {
    inner: Arc<Mutex<HashMap<String, (u64, String)>>>,
}

impl MemorySeedLedger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> HashMap<String, (u64, String)> {
        self.inner.lock().expect("poison").clone()
    }
}

impl SeedLedger for MemorySeedLedger {
    fn get(&self, id: &str) -> SeedFuture<'_, Option<(u64, String)>> {
        let id = id.to_string();
        Box::pin(async move { Ok(self.inner.lock().expect("poison").get(&id).cloned()) })
    }

    fn record(&self, id: &str, version: u64, checksum: &str) -> SeedFuture<'_, ()> {
        let id = id.to_string();
        let checksum = checksum.to_string();
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .insert(id, (version, checksum));
            Ok(())
        })
    }
}

pub struct SeedRunner {
    registry: SeedRegistry,
    ledger: Arc<dyn SeedLedger>,
    ctx: SeedContext,
}

impl SeedRunner {
    pub fn new(registry: SeedRegistry, ledger: Arc<dyn SeedLedger>, ctx: SeedContext) -> Self {
        Self {
            registry,
            ledger,
            ctx,
        }
    }

    pub async fn run_pending(&self, force: bool) -> Result<Vec<SeedRunOutcome>, SeedError> {
        let mut outcomes = Vec::new();
        for seeder in self.registry.ordered() {
            outcomes.push(self.run_seeder(seeder.as_ref(), force).await?);
        }
        Ok(outcomes)
    }

    pub async fn run_one(&self, id: &str, force: bool) -> Result<SeedRunOutcome, SeedError> {
        let seeder = self
            .registry
            .get(id)
            .ok_or_else(|| SeedError::UnknownId(id.to_string()))?
            .clone();
        self.run_seeder(seeder.as_ref(), force).await
    }

    async fn run_seeder(
        &self,
        seeder: &dyn Seeder,
        force: bool,
    ) -> Result<SeedRunOutcome, SeedError> {
        match self.ledger.get(seeder.id()).await? {
            Some((version, checksum))
                if version == seeder.version() && checksum == seeder.checksum() && !force =>
            {
                return Ok(SeedRunOutcome::AlreadyApplied);
            }
            Some((version, checksum))
                if version == seeder.version() && checksum != seeder.checksum() && !force =>
            {
                return Err(SeedError::ChecksumChanged {
                    id: seeder.id().to_string(),
                    version,
                });
            }
            Some(_) if !force => {
                // Higher/lower version with different checksum: treat as pending apply.
            }
            _ => {}
        }

        let report = seeder.run(&self.ctx).await.map_err(|err| match err {
            SeedError::RunFailed { .. } => err,
            other => SeedError::RunFailed {
                id: seeder.id().to_string(),
                message: other.to_string(),
            },
        })?;

        self.ledger
            .record(seeder.id(), seeder.version(), seeder.checksum())
            .await?;
        Ok(SeedRunOutcome::Applied(report))
    }
}
