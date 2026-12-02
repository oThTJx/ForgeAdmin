use forge_kernel::di::ContainerBuilder;
use forge_seed::{
    context, MemorySeedLedger, SeedContext, SeedError, SeedFuture, SeedLedger, SeedRegistry,
    SeedReport, SeedRunOutcome, SeedRunner, Seeder,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

struct RecordingSeeder {
    id: &'static str,
    version: u64,
    order: i32,
    checksum: String,
    runs: Arc<AtomicU64>,
    fail_after_write: bool,
    writes: Arc<Mutex<Vec<&'static str>>>,
}

impl RecordingSeeder {
    fn new(id: &'static str, version: u64, order: i32, checksum: &str) -> Self {
        Self {
            id,
            version,
            order,
            checksum: checksum.into(),
            runs: Arc::new(AtomicU64::new(0)),
            fail_after_write: false,
            writes: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl Seeder for RecordingSeeder {
    fn id(&self) -> &'static str {
        self.id
    }
    fn version(&self) -> u64 {
        self.version
    }
    fn order(&self) -> i32 {
        self.order
    }
    fn checksum(&self) -> &str {
        &self.checksum
    }
    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            self.runs.fetch_add(1, Ordering::SeqCst);
            self.writes.lock().unwrap().push(self.id);
            if self.fail_after_write {
                return Err(SeedError::RunFailed {
                    id: self.id.to_string(),
                    message: "boom after partial write".into(),
                });
            }
            Ok(SeedReport {
                inserted: 1,
                updated: 0,
            })
        })
    }
}

fn empty_ctx() -> SeedContext {
    context(ContainerBuilder::new().build().unwrap())
}

#[tokio::test]
async fn rejects_duplicate_ids() {
    let mut reg = SeedRegistry::new();
    let a = Arc::new(RecordingSeeder::new("a", 1, 10, "c1"));
    reg.register(a.clone()).unwrap();
    let err = reg
        .register(Arc::new(RecordingSeeder::new("a", 2, 1, "c2")))
        .unwrap_err();
    assert!(matches!(err, SeedError::DuplicateId(_)));
}

#[tokio::test]
async fn runs_in_order_then_skips_unchanged() {
    let mut reg = SeedRegistry::new();
    let late = Arc::new(RecordingSeeder::new("late", 1, 20, "c-late"));
    let early = Arc::new(RecordingSeeder::new("early", 1, 5, "c-early"));
    reg.register(late.clone()).unwrap();
    reg.register(early.clone()).unwrap();
    let ledger = Arc::new(MemorySeedLedger::new());
    let runner = SeedRunner::new(reg, ledger.clone(), empty_ctx());

    let first = runner.run_pending(false).await.unwrap();
    assert_eq!(first.len(), 2);
    assert!(matches!(first[0], SeedRunOutcome::Applied(_)));
    assert!(matches!(first[1], SeedRunOutcome::Applied(_)));
    assert_eq!(early.writes.lock().unwrap().as_slice(), &["early"]);
    assert_eq!(late.writes.lock().unwrap().as_slice(), &["late"]);
    // early must run before late
    assert_eq!(early.runs.load(Ordering::SeqCst), 1);
    assert_eq!(late.runs.load(Ordering::SeqCst), 1);

    let second = runner.run_pending(false).await.unwrap();
    assert!(second.iter().all(|o| matches!(o, SeedRunOutcome::AlreadyApplied)));
    assert_eq!(early.runs.load(Ordering::SeqCst), 1);
    assert_eq!(late.runs.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn pending_and_run_one() {
    let mut reg = SeedRegistry::new();
    let a = Arc::new(RecordingSeeder::new("a", 1, 1, "ca"));
    let b = Arc::new(RecordingSeeder::new("b", 1, 2, "cb"));
    reg.register(a).unwrap();
    reg.register(b).unwrap();
    let ledger = Arc::new(MemorySeedLedger::new());
    let pending = reg.pending(ledger.as_ref()).await.unwrap();
    assert_eq!(pending, vec!["a".to_string(), "b".to_string()]);

    let runner = SeedRunner::new(reg, ledger.clone(), empty_ctx());
    let out = runner.run_one("a", false).await.unwrap();
    assert!(matches!(out, SeedRunOutcome::Applied(_)));
    let pending = runner
        .run_one("a", false)
        .await
        .unwrap();
    assert!(matches!(pending, SeedRunOutcome::AlreadyApplied));
    assert_eq!(
        ledger.snapshot().get("a"),
        Some(&(1, "ca".to_string()))
    );
}

#[tokio::test]
async fn changed_checksum_requires_force() {
    let mut reg = SeedRegistry::new();
    let first = Arc::new(RecordingSeeder::new("menus", 1, 1, "v1"));
    reg.register(first.clone()).unwrap();
    let ledger = Arc::new(MemorySeedLedger::new());
    let runner = SeedRunner::new(reg, ledger.clone(), empty_ctx());
    runner.run_one("menus", false).await.unwrap();

    let mut reg2 = SeedRegistry::new();
    let changed = Arc::new(RecordingSeeder::new("menus", 1, 1, "v2"));
    reg2.register(changed.clone()).unwrap();
    let runner2 = SeedRunner::new(reg2, ledger.clone(), empty_ctx());
    let err = runner2.run_one("menus", false).await.unwrap_err();
    assert!(matches!(err, SeedError::ChecksumChanged { .. }));
    assert_eq!(changed.runs.load(Ordering::SeqCst), 0);

    let out = runner2.run_one("menus", true).await.unwrap();
    assert!(matches!(out, SeedRunOutcome::Applied(_)));
    assert_eq!(changed.runs.load(Ordering::SeqCst), 1);
    assert_eq!(
        ledger.snapshot().get("menus"),
        Some(&(1, "v2".to_string()))
    );
}

#[tokio::test]
async fn failed_run_does_not_record_success() {
    let mut reg = SeedRegistry::new();
    let mut seeder = RecordingSeeder::new("partial", 1, 1, "c");
    seeder.fail_after_write = true;
    let seeder = Arc::new(seeder);
    reg.register(seeder.clone()).unwrap();
    let ledger = Arc::new(MemorySeedLedger::new());
    let runner = SeedRunner::new(reg, ledger.clone(), empty_ctx());
    let err = runner.run_pending(false).await.unwrap_err();
    assert!(matches!(err, SeedError::RunFailed { .. }));
    assert!(ledger.snapshot().is_empty(), "no success ledger row");
    assert_eq!(seeder.writes.lock().unwrap().as_slice(), &["partial"]);
}
