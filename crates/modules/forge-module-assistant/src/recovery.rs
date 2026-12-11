//! Lease / in-flight recovery for assistant durable runs.

use forge_assistant::{AssistantAgentStore, AssistantStoreError, RunLease};

/// Outcome of a recovery scan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    pub expired_leases: usize,
    pub interrupted_attempts: usize,
    pub unknown_effects: usize,
    /// Orphaned non-terminal runs that should be resumed by the host.
    pub resumable: Vec<String>,
}

/// Release expired leases so a new owner can acquire with a greater fencing token.
pub async fn recover_stale_work(
    store: &dyn AssistantAgentStore,
    leases: &[RunLease],
    now_unix: u64,
) -> Result<RecoveryReport, AssistantStoreError> {
    let mut report = RecoveryReport::default();
    for lease in leases {
        if lease.expires_at_unix <= now_unix {
            store.release_lease(lease).await?;
            report.expired_leases = report.expired_leases.saturating_add(1);
        }
    }
    Ok(report)
}

/// Host tick: expired leases, stale model attempts, stale in-flight effects,
/// and orphaned non-terminal runs ready to resume.
pub async fn recover_assistant_tick(
    store: &dyn AssistantAgentStore,
    now_unix: u64,
    effect_stale_secs: u64,
) -> Result<RecoveryReport, AssistantStoreError> {
    let leases = store.list_expired_leases(now_unix, 100).await?;
    let mut report = recover_stale_work(store, &leases, now_unix).await?;
    let cutoff = now_unix.saturating_sub(effect_stale_secs);
    let interrupted = store.mark_inflight_attempts_interrupted(cutoff).await?;
    report.interrupted_attempts = usize::try_from(interrupted).unwrap_or(usize::MAX);
    let marked = store.mark_inflight_effects_unknown(cutoff).await?;
    report.unknown_effects = usize::try_from(marked).unwrap_or(usize::MAX);
    report.resumable = store
        .list_resumable_runs(now_unix, effect_stale_secs, 32)
        .await?;
    Ok(report)
}
