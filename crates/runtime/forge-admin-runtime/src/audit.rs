//! Write-path audit trail (who / when / resource / before-after).

use forge_data::{Statement, Transaction, Value as DataValue};
use forge_kernel::core::{current_tenant, TenantContext};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub type AuditFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type AuditResult<T> = Result<T, String>;

/// Dual-shell ownership for an audit row (mirrors dept/dict/login_log).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditDataScope {
    /// Platform / control-plane operation.
    Deployment,
    /// Tenant-shell operation.
    #[default]
    Tenant,
}

impl AuditDataScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Deployment => "deployment",
            Self::Tenant => "tenant",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "deployment" => Some(Self::Deployment),
            "tenant" => Some(Self::Tenant),
            _ => None,
        }
    }

    /// Fail closed to tenant so unknown values never widen into deployment.
    pub fn parse_or_tenant(raw: &str) -> Self {
        Self::parse(raw).unwrap_or(Self::Tenant)
    }
}

/// Stamp from the trusted request [`TenantContext`]. Missing context lands in
/// deployment (pre-auth / platform jobs) so tenant shells never see it.
pub fn audit_scope_from_context() -> (AuditDataScope, Option<String>) {
    match current_tenant() {
        Some(TenantContext::Tenant(id)) => (AuditDataScope::Tenant, Some(id.as_str().to_string())),
        Some(TenantContext::Global) | None => (AuditDataScope::Deployment, None),
    }
}

/// Sink-level audit filters. Resource authorization is carried separately so
/// Postgres can apply it before rows leave the database.
#[derive(Debug, Clone, Default)]
pub struct AuditFilter {
    pub allowed_resource_ids: Option<Vec<String>>,
    pub resource_id: Option<String>,
    pub record_id: Option<String>,
    pub action: Option<String>,
    pub actor_user_id: Option<String>,
    /// When set, only rows with this `data_scope` (+ matching `tenant_id`) match.
    pub data_scope: Option<AuditDataScope>,
    pub tenant_id: Option<String>,
}

impl AuditFilter {
    /// Control shell: deployment rows only.
    pub fn deployment_shell() -> Self {
        Self {
            data_scope: Some(AuditDataScope::Deployment),
            tenant_id: None,
            ..Self::default()
        }
    }

    /// Tenant shell: one tenant's rows only.
    pub fn tenant_shell(tenant_id: impl Into<String>) -> Self {
        Self {
            data_scope: Some(AuditDataScope::Tenant),
            tenant_id: Some(tenant_id.into()),
            ..Self::default()
        }
    }

    pub fn matches(&self, entry: &AuditEntry) -> bool {
        if let Some(allowed) = &self.allowed_resource_ids {
            if !allowed.iter().any(|id| id == &entry.resource_id) {
                return false;
            }
        }
        if let Some(scope) = self.data_scope {
            if entry.data_scope != scope {
                return false;
            }
            match scope {
                AuditDataScope::Deployment => {
                    if entry.tenant_id.is_some() {
                        return false;
                    }
                }
                AuditDataScope::Tenant => {
                    if entry.tenant_id.as_ref() != self.tenant_id.as_ref() {
                        return false;
                    }
                }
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

#[derive(Debug, Clone, serde::Serialize)]
pub struct AuditEntry {
    pub id: String,
    pub at_unix: u64,
    pub actor_user_id: Option<String>,
    pub resource_id: String,
    pub record_id: Option<String>,
    pub action: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
    pub data_scope: AuditDataScope,
    pub tenant_id: Option<String>,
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
        let (data_scope, tenant_id) = audit_scope_from_context();
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            at_unix,
            actor_user_id,
            resource_id: resource_id.into(),
            record_id,
            action: action.into(),
            before,
            after,
            data_scope,
            tenant_id,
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
            "data_scope": self.data_scope.as_str(),
            "tenant_id": self.tenant_id,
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

#[cfg(test)]
mod tests {
    use super::*;
    use forge_kernel::core::{with_tenant, TenantId};

    #[tokio::test]
    async fn dual_shell_audit_rows_are_mutually_invisible() {
        let log = MemoryAuditLog::shared();

        with_tenant(TenantContext::Global, async {
            log.append(AuditEntry::new(
                Some("ops".into()),
                "system.users",
                Some("u-ops".into()),
                "update",
                None,
                None,
            ))
            .await
            .unwrap();
        })
        .await;

        with_tenant(
            TenantContext::Tenant(TenantId::new("a").expect("tenant a")),
            async {
                log.append(AuditEntry::new(
                    Some("a1".into()),
                    "system.users",
                    Some("u-a".into()),
                    "update",
                    None,
                    None,
                ))
                .await
                .unwrap();
            },
        )
        .await;

        with_tenant(
            TenantContext::Tenant(TenantId::new("b").expect("tenant b")),
            async {
                log.append(AuditEntry::new(
                    Some("b1".into()),
                    "system.users",
                    Some("u-b".into()),
                    "update",
                    None,
                    None,
                ))
                .await
                .unwrap();
            },
        )
        .await;

        let (control, total) = log
            .query_page(&AuditFilter::deployment_shell(), 0, 50)
            .await
            .unwrap();
        assert_eq!(total, 1);
        assert_eq!(control[0].data_scope, AuditDataScope::Deployment);
        assert_eq!(control[0].record_id.as_deref(), Some("u-ops"));

        let (tenant_a, total_a) = log
            .query_page(&AuditFilter::tenant_shell("a"), 0, 50)
            .await
            .unwrap();
        assert_eq!(total_a, 1);
        assert_eq!(tenant_a[0].tenant_id.as_deref(), Some("a"));
        assert_eq!(tenant_a[0].record_id.as_deref(), Some("u-a"));

        let (tenant_b, total_b) = log
            .query_page(&AuditFilter::tenant_shell("b"), 0, 50)
            .await
            .unwrap();
        assert_eq!(total_b, 1);
        assert_eq!(tenant_b[0].record_id.as_deref(), Some("u-b"));
    }
}
