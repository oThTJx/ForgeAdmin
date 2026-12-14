//! Cron schedule persistence contract + in-memory implementation.

use forge_jobs::ScheduleSpec;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub type ScheduleResult<T> = Result<T, String>;
pub type ScheduleFuture<'a, T> = Pin<Box<dyn Future<Output = ScheduleResult<T>> + Send + 'a>>;

#[derive(Debug, Clone)]
pub struct DueSchedule {
    pub spec: ScheduleSpec,
    pub fire_at_unix: u64,
    pub lease_token: String,
}

pub trait ScheduleStore: Send + Sync {
    fn list(&self) -> ScheduleFuture<'_, Vec<ScheduleSpec>>;
    fn get(&self, id: String) -> ScheduleFuture<'_, Option<ScheduleSpec>>;
    fn save(&self, spec: ScheduleSpec) -> ScheduleFuture<'_, ()>;
    fn delete(&self, id: String) -> ScheduleFuture<'_, ()>;

    fn claim_due(&self, _now: u64, _limit: usize) -> ScheduleFuture<'_, Vec<DueSchedule>> {
        Box::pin(async { Err("schedule_claim_unsupported".into()) })
    }

    fn mark_fired<'a>(
        &'a self,
        _id: &'a str,
        _token: &'a str,
        _fire_at: u64,
        _next_fire: u64,
    ) -> ScheduleFuture<'a, ()> {
        Box::pin(async { Err("schedule_mark_unsupported".into()) })
    }

    fn release_due<'a>(&'a self, _id: &'a str, _token: &'a str) -> ScheduleFuture<'a, ()> {
        Box::pin(async { Err("schedule_release_unsupported".into()) })
    }

    fn record_error<'a>(&'a self, _id: &'a str, _message: &'a str) -> ScheduleFuture<'a, ()> {
        Box::pin(async { Err("schedule_error_unsupported".into()) })
    }
}

/// In-process schedule store for examples / unit tests (not durable).
#[derive(Clone, Default)]
pub struct MemoryScheduleStore {
    inner: Arc<Mutex<Vec<ScheduleSpec>>>,
    leases: Arc<Mutex<HashMap<String, (u64, String)>>>,
}

impl MemoryScheduleStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    fn compute_next(spec: &ScheduleSpec, now: u64) -> ScheduleResult<Option<u64>> {
        spec.next_occurrence(now)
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
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let mut guard = self.inner.lock().expect("poison");
            let existing = guard.iter().position(|s| s.id == spec.id);
            let mut next = spec;
            if let Some(idx) = existing {
                let changed = guard[idx].cron != next.cron
                    || guard[idx].timezone != next.timezone
                    || guard[idx].enabled != next.enabled;
                if changed {
                    next.next_fire_at_unix = None;
                    self.leases.lock().expect("poison").remove(&next.id);
                }
            }
            if next.next_fire_at_unix.is_none() {
                match Self::compute_next(&next, now)? {
                    Some(value) => next.next_fire_at_unix = Some(value),
                    None => return Err("cron has no occurrence within 8 years".into()),
                }
            }
            match existing {
                Some(idx) => guard[idx] = next,
                None => guard.push(next),
            }
            Ok(())
        })
    }

    fn delete(&self, id: String) -> ScheduleFuture<'_, ()> {
        Box::pin(async move {
            self.inner.lock().expect("poison").retain(|s| s.id != id);
            self.leases.lock().expect("poison").remove(&id);
            Ok(())
        })
    }

    fn claim_due(&self, now: u64, limit: usize) -> ScheduleFuture<'_, Vec<DueSchedule>> {
        Box::pin(async move {
            if limit == 0 {
                return Ok(Vec::new());
            }
            let specs = self.inner.lock().expect("poison");
            let mut leases = self.leases.lock().expect("poison");
            let mut due: Vec<usize> = specs
                .iter()
                .enumerate()
                .filter(|(_, spec)| {
                    spec.enabled
                        && spec.next_fire_at_unix.is_some_and(|fire_at| fire_at <= now)
                        && leases
                            .get(&spec.id)
                            .map(|(until, _)| *until <= now)
                            .unwrap_or(true)
                })
                .map(|(idx, _)| idx)
                .collect();
            due.sort_by_key(|idx| {
                (
                    specs[*idx].next_fire_at_unix.unwrap_or(u64::MAX),
                    specs[*idx].id.clone(),
                )
            });
            due.truncate(limit);

            let lease_until = now.saturating_add(60);
            let mut out = Vec::with_capacity(due.len());
            for idx in due {
                let spec = &specs[idx];
                let token = Uuid::new_v4().to_string();
                leases.insert(spec.id.clone(), (lease_until, token.clone()));
                out.push(DueSchedule {
                    spec: spec.clone(),
                    fire_at_unix: spec.next_fire_at_unix.unwrap_or(now),
                    lease_token: token,
                });
            }
            Ok(out)
        })
    }

    fn mark_fired<'a>(
        &'a self,
        id: &'a str,
        token: &'a str,
        fire_at: u64,
        next_fire: u64,
    ) -> ScheduleFuture<'a, ()> {
        Box::pin(async move {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let mut specs = self.inner.lock().expect("poison");
            let mut leases = self.leases.lock().expect("poison");
            let valid = leases
                .get(id)
                .map(|(until, stored)| stored == token && *until > now)
                .unwrap_or(false);
            if !valid {
                return Err("lease_lost".into());
            }
            let Some(spec) = specs.iter_mut().find(|spec| spec.id == id) else {
                return Err("lease_lost".into());
            };
            spec.next_fire_at_unix = Some(next_fire);
            spec.last_fire_at_unix = Some(fire_at);
            spec.last_error = None;
            leases.remove(id);
            Ok(())
        })
    }

    fn release_due<'a>(&'a self, id: &'a str, token: &'a str) -> ScheduleFuture<'a, ()> {
        Box::pin(async move {
            let mut leases = self.leases.lock().expect("poison");
            let matches = leases
                .get(id)
                .map(|(_, stored)| stored == token)
                .unwrap_or(false);
            if !matches {
                return Err("lease_lost".into());
            }
            leases.remove(id);
            Ok(())
        })
    }

    fn record_error<'a>(&'a self, id: &'a str, message: &'a str) -> ScheduleFuture<'a, ()> {
        Box::pin(async move {
            let mut specs = self.inner.lock().expect("poison");
            let Some(spec) = specs.iter_mut().find(|spec| spec.id == id) else {
                return Err("schedule_not_found".into());
            };
            spec.last_error = Some(message.to_string());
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
            priority: 0,
            misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
            next_fire_at_unix: None,
            last_fire_at_unix: None,
            last_error: None,
            enqueued_by: None,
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
    async fn save_computes_next_fire_at_when_absent() {
        let store = MemoryScheduleStore::new();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        store.save(spec("s")).await.unwrap();

        let saved = store.get("s".into()).await.unwrap().unwrap();
        assert!(saved.next_fire_at_unix.unwrap() > now);
    }

    #[tokio::test]
    async fn claim_due_orders_by_next_fire_and_honors_limit() {
        let store = MemoryScheduleStore::new();
        for (id, next) in [("late", 100), ("early", 90), ("middle", 95)] {
            let mut s = spec(id);
            s.next_fire_at_unix = Some(next);
            store.save(s).await.unwrap();
        }

        let due = store.claim_due(100, 2).await.unwrap();
        let ids: Vec<_> = due.iter().map(|d| d.spec.id.as_str()).collect();
        assert_eq!(ids, vec!["early", "middle"]);
        assert_eq!(due[0].fire_at_unix, 90);
    }

    #[tokio::test]
    async fn claim_due_skips_leased_schedules() {
        let store = MemoryScheduleStore::new();
        let mut s = spec("s");
        s.next_fire_at_unix = Some(100);
        store.save(s).await.unwrap();

        let first = store.claim_due(100, 10).await.unwrap();
        assert_eq!(first.len(), 1);
        assert!(store.claim_due(100, 10).await.unwrap().is_empty());

        store.release_due("s", &first[0].lease_token).await.unwrap();
        assert_eq!(store.claim_due(100, 10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn mark_fired_advances_next_fire_and_clears_lease() {
        let store = MemoryScheduleStore::new();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut s = spec("s");
        s.next_fire_at_unix = Some(now);
        s.last_error = Some("old".into());
        store.save(s).await.unwrap();
        let due = store.claim_due(now, 1).await.unwrap().remove(0);

        store
            .mark_fired("s", &due.lease_token, now, now + 60)
            .await
            .unwrap();
        let saved = store.get("s".into()).await.unwrap().unwrap();
        assert_eq!(saved.next_fire_at_unix, Some(now + 60));
        assert_eq!(saved.last_fire_at_unix, Some(now));
        assert_eq!(saved.last_error, None);
        assert!(store.claim_due(now, 1).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn release_due_allows_same_minute_retry() {
        let store = MemoryScheduleStore::new();
        let mut s = spec("s");
        s.next_fire_at_unix = Some(100);
        store.save(s).await.unwrap();
        let first = store.claim_due(100, 1).await.unwrap().remove(0);
        store.release_due("s", &first.lease_token).await.unwrap();
        let second = store.claim_due(100, 1).await.unwrap().remove(0);
        assert_ne!(first.lease_token, second.lease_token);
    }

    #[tokio::test]
    async fn stale_mark_fired_is_rejected() {
        let store = MemoryScheduleStore::new();
        let mut s = spec("s");
        s.next_fire_at_unix = Some(100);
        store.save(s).await.unwrap();
        let due = store.claim_due(100, 1).await.unwrap().remove(0);

        let err = store
            .mark_fired("s", "wrong-token", 100, 160)
            .await
            .expect_err("stale token");
        assert_eq!(err, "lease_lost");
        assert_eq!(due.spec.next_fire_at_unix, Some(100));
    }

    #[tokio::test]
    async fn save_recomputes_next_fire_when_definition_changes() {
        let store = MemoryScheduleStore::new();
        let mut s = spec("s");
        s.next_fire_at_unix = Some(100);
        store.save(s.clone()).await.unwrap();

        s.cron = "*/5 * * * *".into();
        store.save(s).await.unwrap();
        let saved = store.get("s".into()).await.unwrap().unwrap();
        assert!(saved.next_fire_at_unix.unwrap() > 100);
    }
}
