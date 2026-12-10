//! Cron schedule persistence contract + in-memory implementation.

use forge_jobs::ScheduleSpec;
use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub type ScheduleResult<T> = Result<T, String>;
pub type ScheduleFuture<'a, T> = Pin<Box<dyn Future<Output = ScheduleResult<T>> + Send + 'a>>;

pub trait ScheduleStore: Send + Sync {
    fn list(&self) -> ScheduleFuture<'_, Vec<ScheduleSpec>>;
    fn get(&self, id: String) -> ScheduleFuture<'_, Option<ScheduleSpec>>;
    fn save(&self, spec: ScheduleSpec) -> ScheduleFuture<'_, ()>;
    fn delete(&self, id: String) -> ScheduleFuture<'_, ()>;

    /// Claim one `(schedule, UTC minute)` tick. Must return `true` for exactly
    /// one caller across processes/instances. Default: never claim.
    fn try_claim_fire<'a>(
        &'a self,
        _schedule_id: &'a str,
        _fire_minute: u64,
    ) -> ScheduleFuture<'a, bool> {
        Box::pin(async { Ok(false) })
    }

    /// Release a claim after a failed enqueue so the next tick can retry it.
    fn release_fire<'a>(
        &'a self,
        _schedule_id: &'a str,
        _fire_minute: u64,
    ) -> ScheduleFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    /// Drop fire-ledger rows older than `before_minute`. Returns rows removed.
    fn prune_fires(&self, _before_minute: u64) -> ScheduleFuture<'_, u64> {
        Box::pin(async { Ok(0) })
    }
}

/// In-process schedule store for examples / unit tests (not durable).
#[derive(Clone, Default)]
pub struct MemoryScheduleStore {
    inner: Arc<Mutex<Vec<ScheduleSpec>>>,
    fires: Arc<Mutex<HashSet<(String, u64)>>>,
}

impl MemoryScheduleStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }
}

impl ScheduleStore for MemoryScheduleStore {
    fn list(&self) -> ScheduleFuture<'_, Vec<ScheduleSpec>> {
        Box::pin(async move { Ok(self.inner.lock().expect("poison").clone()) })
    }

    fn get(&self, id: String) -> ScheduleFuture<'_, Option<ScheduleSpec>> {
        Box::pin(async move {
            Ok(self
                .inner
                .lock()
                .expect("poison")
                .iter()
                .find(|s| s.id == id)
                .cloned())
        })
    }

    fn save(&self, spec: ScheduleSpec) -> ScheduleFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            match guard.iter_mut().find(|s| s.id == spec.id) {
                Some(existing) => *existing = spec,
                None => guard.push(spec),
            }
            Ok(())
        })
    }

    fn delete(&self, id: String) -> ScheduleFuture<'_, ()> {
        Box::pin(async move {
            self.inner.lock().expect("poison").retain(|s| s.id != id);
            Ok(())
        })
    }

    fn try_claim_fire<'a>(
        &'a self,
        schedule_id: &'a str,
        fire_minute: u64,
    ) -> ScheduleFuture<'a, bool> {
        Box::pin(async move {
            Ok(self
                .fires
                .lock()
                .expect("poison")
                .insert((schedule_id.to_string(), fire_minute)))
        })
    }

    fn release_fire<'a>(
        &'a self,
        schedule_id: &'a str,
        fire_minute: u64,
    ) -> ScheduleFuture<'a, ()> {
        Box::pin(async move {
            self.fires
                .lock()
                .expect("poison")
                .remove(&(schedule_id.to_string(), fire_minute));
            Ok(())
        })
    }

    fn prune_fires(&self, before_minute: u64) -> ScheduleFuture<'_, u64> {
        Box::pin(async move {
            let mut fires = self.fires.lock().expect("poison");
            let before = fires.len();
            fires.retain(|(_, minute)| *minute >= before_minute);
            Ok((before - fires.len()) as u64)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spec(id: &str) -> ScheduleSpec {
        ScheduleSpec {
            id: id.into(),
            job: "demo.echo".into(),
            cron: "* * * * *".into(),
            payload: json!({}),
            enabled: true,
            timezone: "UTC".into(),
        }
    }

    #[tokio::test]
    async fn save_upserts_and_deletes() {
        let store = MemoryScheduleStore::new();
        store.save(spec("a")).await.unwrap();
        store.save(spec("b")).await.unwrap();
        assert_eq!(store.list().await.unwrap().len(), 2);

        let mut updated = spec("a");
        updated.enabled = false;
        store.save(updated).await.unwrap();
        assert!(!store.get("a".into()).await.unwrap().unwrap().enabled);

        store.delete("a".into()).await.unwrap();
        assert!(store.get("a".into()).await.unwrap().is_none());
        assert_eq!(store.list().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn fire_claim_is_once_per_minute_and_releasable() {
        let store = MemoryScheduleStore::new();
        assert!(store.try_claim_fire("s1", 100).await.unwrap());
        assert!(
            !store.try_claim_fire("s1", 100).await.unwrap(),
            "same tick must not fire twice"
        );
        assert!(store.try_claim_fire("s1", 101).await.unwrap());

        store.release_fire("s1", 100).await.unwrap();
        assert!(
            store.try_claim_fire("s1", 100).await.unwrap(),
            "released tick can be retried"
        );
    }

    #[tokio::test]
    async fn prune_fires_keeps_recent_minutes() {
        let store = MemoryScheduleStore::new();
        store.try_claim_fire("s1", 100).await.unwrap();
        store.try_claim_fire("s1", 200).await.unwrap();
        assert_eq!(store.prune_fires(150).await.unwrap(), 1);
        assert!(
            store.try_claim_fire("s1", 100).await.unwrap(),
            "pruned tick can be claimed again"
        );
        assert!(!store.try_claim_fire("s1", 200).await.unwrap());
    }
}
