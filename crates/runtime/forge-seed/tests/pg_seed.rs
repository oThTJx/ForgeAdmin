//! Postgres seed ledger. Soft-skips without `FORGE_DATABASE_URL`.
#![cfg(feature = "postgres")]

use forge_data_postgres::PgDatabase;
use forge_kernel::di::ContainerBuilder;
use forge_seed::{
    context, SeedContext, SeedError, SeedFuture, SeedLedger, SeedRegistry, SeedReport,
    SeedRunOutcome, SeedRunner, Seeder, DEFAULT_SEED_LOCK_KEY, PgSeedStore,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

struct CountingSeeder {
    id: &'static str,
    checksum: &'static str,
    runs: Arc<AtomicU64>,
    fail: bool,
}

impl Seeder for CountingSeeder {
    fn id(&self) -> &'static str {
        self.id
    }
    fn version(&self) -> u64 {
        1
    }
    fn order(&self) -> i32 {
        1
    }
    fn checksum(&self) -> &str {
        self.checksum
    }
    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            self.runs.fetch_add(1, Ordering::SeqCst);
            // Hold briefly so concurrent runners contend on the advisory lock.
            tokio::time::sleep(Duration::from_millis(50)).await;
            if self.fail {
                return Err(SeedError::RunFailed {
                    id: self.id.to_string(),
                    message: "forced failure".into(),
                });
            }
            Ok(SeedReport {
                inserted: 1,
                updated: 0,
            })
        })
    }
}

async fn open_store() -> Option<PgSeedStore> {
    let Ok(url) = std::env::var("FORGE_DATABASE_URL") else {
        eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
        return None;
    };
    if url.trim().is_empty() {
        eprintln!("FORGE_DATABASE_URL empty — explicit Postgres skip");
        return None;
    }
    let db = PgDatabase::connect(&url).await.expect("connect");
    let store = PgSeedStore::new(db);
    store.ensure_schema().await.expect("schema");
    Some(store)
}

fn empty_ctx() -> SeedContext {
    context(ContainerBuilder::new().build().unwrap())
}

#[tokio::test]
async fn concurrent_pending_runs_serialize() {
    let Some(store) = open_store().await else {
        return;
    };
    let seed_id = "forge.test.concurrent";
    // Clean prior runs.
    let _ = sqlx::query("DELETE FROM forge_seed_history WHERE seed_id = $1")
        .bind(seed_id)
        .execute(store.database().pool())
        .await;

    let runs = Arc::new(AtomicU64::new(0));
    let make_runner = |store: PgSeedStore, runs: Arc<AtomicU64>| {
        let mut reg = SeedRegistry::new();
        reg.register(Arc::new(CountingSeeder {
            id: seed_id,
            checksum: "c1",
            runs,
            fail: false,
        }))
        .unwrap();
        SeedRunner::new(reg, Arc::new(store), empty_ctx())
    };

    let store_a = store.clone();
    let store_b = store.clone();
    let runs_a = runs.clone();
    let runs_b = runs.clone();

    let a = tokio::spawn(async move {
        let ledger = store_a.clone();
        store_a
            .run_locked(DEFAULT_SEED_LOCK_KEY, async move |_db| {
                make_runner(ledger, runs_a).run_pending(false).await
            })
            .await
    });
    let b = tokio::spawn(async move {
        let ledger = store_b.clone();
        store_b
            .run_locked(DEFAULT_SEED_LOCK_KEY, async move |_db| {
                make_runner(ledger, runs_b).run_pending(false).await
            })
            .await
    });

    let ra = a.await.unwrap().unwrap();
    let rb = b.await.unwrap().unwrap();
    let applied = [&ra[..], &rb[..]]
        .into_iter()
        .flatten()
        .filter(|o| matches!(o, SeedRunOutcome::Applied(_)))
        .count();
    let already = [&ra[..], &rb[..]]
        .into_iter()
        .flatten()
        .filter(|o| matches!(o, SeedRunOutcome::AlreadyApplied))
        .count();
    assert_eq!(applied, 1, "exactly one apply");
    assert_eq!(already, 1, "other observes already applied");
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn failed_run_leaves_no_ledger_row() {
    let Some(store) = open_store().await else {
        return;
    };
    let seed_id = "forge.test.fail";
    let _ = sqlx::query("DELETE FROM forge_seed_history WHERE seed_id = $1")
        .bind(seed_id)
        .execute(store.database().pool())
        .await;

    let mut reg = SeedRegistry::new();
    reg.register(Arc::new(CountingSeeder {
        id: seed_id,
        checksum: "c1",
        runs: Arc::new(AtomicU64::new(0)),
        fail: true,
    }))
    .unwrap();
    let runner = SeedRunner::new(reg, Arc::new(store.clone()), empty_ctx());
    let err = store
        .run_locked(DEFAULT_SEED_LOCK_KEY, async move |_db| {
            runner.run_pending(false).await
        })
        .await
        .unwrap_err();
    assert!(matches!(err, SeedError::RunFailed { .. }));
    assert!(store.get(seed_id).await.unwrap().is_none());
}

#[tokio::test]
async fn checksum_change_without_force_fails() {
    let Some(store) = open_store().await else {
        return;
    };
    let seed_id = "forge.test.checksum";
    let _ = sqlx::query("DELETE FROM forge_seed_history WHERE seed_id = $1")
        .bind(seed_id)
        .execute(store.database().pool())
        .await;

    let mut reg = SeedRegistry::new();
    reg.register(Arc::new(CountingSeeder {
        id: seed_id,
        checksum: "old",
        runs: Arc::new(AtomicU64::new(0)),
        fail: false,
    }))
    .unwrap();
    SeedRunner::new(reg, Arc::new(store.clone()), empty_ctx())
        .run_one(seed_id, false)
        .await
        .unwrap();

    let mut reg2 = SeedRegistry::new();
    reg2.register(Arc::new(CountingSeeder {
        id: seed_id,
        checksum: "new",
        runs: Arc::new(AtomicU64::new(0)),
        fail: false,
    }))
    .unwrap();
    let err = SeedRunner::new(reg2, Arc::new(store.clone()), empty_ctx())
        .run_one(seed_id, false)
        .await
        .unwrap_err();
    assert!(matches!(err, SeedError::ChecksumChanged { .. }));
}
