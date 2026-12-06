//! Cron schedule persistence contract + in-memory implementation.

use forge_jobs::ScheduleSpec;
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
}

/// In-process schedule store for examples / unit tests (not durable).
#[derive(Clone, Default)]
pub struct MemoryScheduleStore {
    inner: Arc<Mutex<Vec<ScheduleSpec>>>,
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
}
