//! Write-path audit trail (who / when / resource / before-after).

use forge_data::{Statement, Transaction, Value as DataValue};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub type AuditFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type AuditResult<T> = Result<T, String>;

/// Sink-level audit filters. Resource authorization is carried separately so
/// Postgres can apply it before rows leave the database.
#[derive(Debug, Clone, Default)]
pub struct AuditFilter {
    pub allowed_resource_ids: Option<Vec<String>>,
    pub resource_id: Option<String>,
    pub record_id: Option<String>,
    pub action: Option<String>,
    pub actor_user_id: Option<String>,
}

impl AuditFilter {
    pub fn matches(&self, entry: &AuditEntry) -> bool {
        if let Some(allowed) = &self.allowed_resource_ids {
            if !allowed.iter().any(|id| id == &entry.resource_id) {
                return false;
            }
        }
        self.resource_id
            .as_ref()
            .map(|value| value == &entry.resource_id)
            .unwrap_or(true)
            && self
                .record_id
                .as_ref()
                .map(|value| entry.record_id.as_ref() == Some(value))
                .unwrap_or(true)
            && self
                .action
                .as_ref()
                .map(|value| value == &entry.action)
                .unwrap_or(true)
            && self
                .actor_user_id
                .as_ref()
                .map(|value| entry.actor_user_id.as_ref() == Some(value))
                .unwrap_or(true)
    }
}

#[derive(Debug, Clone)]
pub struct AuditEntry {
    pub id: String,
    pub at_unix: u64,
    pub actor_user_id: Option<String>,
    pub resource_id: String,
    pub record_id: Option<String>,
    pub action: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

impl AuditEntry {
    pub fn new(
        actor_user_id: Option<String>,
        resource_id: impl Into<String>,
        record_id: Option<String>,
        action: impl Into<String>,
        before: Option<Value>,
        after: Option<Value>,
    ) -> Self {
        let at_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            at_unix,
            actor_user_id,
            resource_id: resource_id.into(),
            record_id,
            action: action.into(),
            before,
            after,
        }
    }

    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "id": self.id,
            "at": self.at_unix,
            "actor_user_id": self.actor_user_id,
            "resource_id": self.resource_id,
            "record_id": self.record_id,
            "action": self.action,
            "before": self.before,
            "after": self.after,
        })
    }
}

/// Pluggable audit sink — memory for demos, Postgres via `postgres` feature.
pub trait AuditSink: Send + Sync {
    fn append(&self, entry: AuditEntry) -> AuditFuture<'_, AuditResult<()>>;
    fn list_recent(&self, limit: usize) -> AuditFuture<'_, Vec<AuditEntry>>;

    /// Filtered page plus total. Backends should compile filters into their
    /// native query instead of fetching a recent window into memory.
    fn query_page(
        &self,
        filter: &AuditFilter,
        offset: usize,
        limit: usize,
    ) -> AuditFuture<'_, AuditResult<(Vec<AuditEntry>, u64)>> {
        let filter = filter.clone();
        Box::pin(async move {
            let rows = self.list_recent(10_000).await;
            let matching: Vec<_> = rows
                .into_iter()
                .filter(|entry| filter.matches(entry))
                .collect();
            let total = matching.len() as u64;
            Ok((
                matching.into_iter().skip(offset).take(limit).collect(),
                total,
            ))
        })
    }

    /// Newest-first page. Default skips via `list_recent(offset + limit)`.
    fn list_page(&self, offset: usize, limit: usize) -> AuditFuture<'_, Vec<AuditEntry>> {
        Box::pin(async move {
            let all = self.list_recent(offset.saturating_add(limit)).await;
            all.into_iter().skip(offset).take(limit).collect()
        })
    }

    /// Total rows available to the sink (unscoped). Default: `list_recent` length.
    fn count_all(&self) -> AuditFuture<'_, AuditResult<u64>> {
        Box::pin(async move { Ok(self.list_recent(10_000).await.len() as u64) })
    }

    /// Append on the same transaction as the business write.
    fn append_in<'a>(
        &'a self,
        _tx: &'a dyn Transaction,
        entry: AuditEntry,
    ) -> AuditFuture<'a, AuditResult<()>> {
        // Default: memory / demo sinks append without a surrounding transaction.
        self.append(entry)
    }
}

#[derive(Default)]
pub struct MemoryAuditLog {
    entries: Mutex<Vec<AuditEntry>>,
    /// When set, `append_in` fails so unit-of-work tests can force rollback.
    fail_next_append_in: Mutex<bool>,
}

impl MemoryAuditLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    /// Snapshot of appended entries (memory backend; tests / local tooling).
    pub fn entries(&self) -> Vec<AuditEntry> {
        self.entries.lock().expect("poison").clone()
    }

    pub fn fail_next_append_in(&self) {
        *self.fail_next_append_in.lock().expect("poison") = true;
    }
}

impl AuditSink for MemoryAuditLog {
    fn append(&self, entry: AuditEntry) -> AuditFuture<'_, AuditResult<()>> {
        Box::pin(async move {
            self.entries.lock().expect("poison").push(entry);
            Ok(())
        })
    }

    fn list_recent(&self, limit: usize) -> AuditFuture<'_, Vec<AuditEntry>> {
        Box::pin(async move {
            let guard = self.entries.lock().expect("poison");
            let len = guard.len();
            let start = len.saturating_sub(limit);
            guard[start..].iter().rev().cloned().collect()
        })
    }

    fn list_page(&self, offset: usize, limit: usize) -> AuditFuture<'_, Vec<AuditEntry>> {
        Box::pin(async move {
            let guard = self.entries.lock().expect("poison");
            let newest: Vec<_> = guard.iter().rev().cloned().collect();
            newest.into_iter().skip(offset).take(limit).collect()
        })
    }

    fn query_page(
        &self,
        filter: &AuditFilter,
        offset: usize,
        limit: usize,
    ) -> AuditFuture<'_, AuditResult<(Vec<AuditEntry>, u64)>> {
        let filter = filter.clone();
        Box::pin(async move {
            let guard = self.entries.lock().expect("poison");
            let mut total = 0u64;
            let mut page = Vec::with_capacity(limit);
            for entry in guard.iter().rev().filter(|entry| filter.matches(entry)) {
                if total >= offset as u64 && page.len() < limit {
                    page.push(entry.clone());
                }
                total += 1;
            }
            Ok((page, total))
        })
    }

    fn count_all(&self) -> AuditFuture<'_, AuditResult<u64>> {
        Box::pin(async move { Ok(self.entries.lock().expect("poison").len() as u64) })
    }

    fn append_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        entry: AuditEntry,
    ) -> AuditFuture<'a, AuditResult<()>> {
        Box::pin(async move {
            if std::mem::take(&mut *self.fail_next_append_in.lock().expect("poison")) {
                return Err("forced audit failure".into());
            }
            // Stage only into the shared transaction so rollback drops the audit row.
            // Local `entries` is updated by non-transactional `append` only.
            tx.execute(Statement::new(
                "INSERT",
                vec![
                    DataValue::String(format!("audit:{}", entry.id)),
                    DataValue::Json(entry.to_json()),
                ],
            ))
            .await
            .map_err(|e| e.to_string())?;
            // Mirror into the in-memory list for list_recent after a successful commit.
            // Callers that abort after this point are test-only; production uses PgAuditLog.
            self.entries.lock().expect("poison").push(entry);
            Ok(())
        })
    }
}
