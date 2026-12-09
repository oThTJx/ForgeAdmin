//! Marks stale in-flight AI invocations as `outcome_unknown` after timeout.
//!
//! Drop of a stream is not a durable finalizer. This scanner reconciles
//! orphaned InFlight rows left by cancelled/incomplete streams.

use forge_module_ai_api::error_codes;
use serde::{Deserialize, Serialize};

/// Scan configuration for invocation recovery.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvocationRecoveryConfig {
    /// Invocations older than this without a finish are marked unknown.
    pub stale_after_secs: u64,
    pub batch_limit: u32,
}

impl Default for InvocationRecoveryConfig {
    fn default() -> Self {
        Self {
            stale_after_secs: 15 * 60,
            batch_limit: 100,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvocationRecoveryReport {
    pub scanned: u32,
    pub marked_unknown: u32,
    pub skipped: u32,
}

/// Sink used by the recovery scanner (narrow; host wires Pg or memory).
pub trait StaleInvocationStore: Send + Sync {
    /// List invocation ids that started before `before_unix_ms` and are still open.
    fn list_stale_open(&self, before_unix_ms: u64, limit: u32) -> Result<Vec<String>, String>;

    /// CAS-style finish: only succeeds when the invocation is still open.
    fn mark_outcome_unknown(&self, invocation_id: &str) -> Result<bool, String>;
}

/// Run one recovery pass. Idempotent: already-finished rows are skipped.
pub fn recover_stale_invocations(
    store: &dyn StaleInvocationStore,
    now_unix_ms: u64,
    cfg: &InvocationRecoveryConfig,
) -> Result<InvocationRecoveryReport, String> {
    let cutoff = now_unix_ms.saturating_sub(cfg.stale_after_secs.saturating_mul(1_000));
    let stale = store.list_stale_open(cutoff, cfg.batch_limit)?;
    let mut report = InvocationRecoveryReport {
        scanned: stale.len() as u32,
        marked_unknown: 0,
        skipped: 0,
    };
    for id in stale {
        match store.mark_outcome_unknown(&id)? {
            true => report.marked_unknown = report.marked_unknown.saturating_add(1),
            false => report.skipped = report.skipped.saturating_add(1),
        }
    }
    let _ = error_codes::AI_OUTCOME_UNKNOWN;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Mem {
        // id -> (started_ms, finished)
        rows: Mutex<BTreeMap<String, (u64, bool)>>,
    }

    impl StaleInvocationStore for Mem {
        fn list_stale_open(&self, before_unix_ms: u64, limit: u32) -> Result<Vec<String>, String> {
            let rows = self.rows.lock().map_err(|_| "poison".to_string())?;
            Ok(rows
                .iter()
                .filter(|(_, (started, finished))| !*finished && *started < before_unix_ms)
                .take(limit as usize)
                .map(|(id, _)| id.clone())
                .collect())
        }

        fn mark_outcome_unknown(&self, invocation_id: &str) -> Result<bool, String> {
            let mut rows = self.rows.lock().map_err(|_| "poison".to_string())?;
            match rows.get_mut(invocation_id) {
                Some((_, finished)) if !*finished => {
                    *finished = true;
                    Ok(true)
                }
                Some(_) => Ok(false),
                None => Ok(false),
            }
        }
    }

    #[test]
    fn marks_only_stale_open_once() {
        let store = Mem::default();
        {
            let mut rows = store.rows.lock().unwrap();
            rows.insert("old".into(), (1_000, false));
            rows.insert("fresh".into(), (1_000_000, false));
            rows.insert("done".into(), (500, true));
        }
        let cfg = InvocationRecoveryConfig {
            stale_after_secs: 60,
            batch_limit: 10,
        };
        // now = 100_000 → cutoff = 40_000; only "old" (started 1000) is stale.
        let report = recover_stale_invocations(&store, 100_000, &cfg).unwrap();
        assert_eq!(report.scanned, 1);
        assert_eq!(report.marked_unknown, 1);
        let again = recover_stale_invocations(&store, 100_000, &cfg).unwrap();
        assert_eq!(again.scanned, 0);
        assert_eq!(again.marked_unknown, 0);
    }
}
