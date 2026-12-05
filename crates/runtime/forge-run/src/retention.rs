//! Run / artifact retention policy (Plan 5 Task 8).

use forge_contracts::run::{RunId, RunStatus};

use crate::lifecycle::RunLifecycleStore;

#[derive(Debug, Clone)]
pub struct RetentionPolicy {
    /// Keep succeeded/cancelled runs this many days.
    pub completed_days: u64,
    /// Failed runs keep step logs; only purge after this longer window (0 = never).
    pub failed_days: u64,
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self {
            completed_days: 30,
            failed_days: 90,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionReport {
    pub purged: Vec<RunId>,
    pub retained_failed: Vec<RunId>,
}

/// Purge expired completed runs. Failed runs retain traces within `failed_days`.
pub fn apply_retention(
    store: &dyn RunLifecycleStore,
    policy: &RetentionPolicy,
    now_unix_secs: u64,
    purge_artifacts: &mut dyn FnMut(&RunId),
) -> RetentionReport {
    let day = 86_400u64;
    let mut purged = Vec::new();
    let mut retained_failed = Vec::new();

    for id in store.list_ids() {
        let Ok(run) = store.load(&id) else {
            continue;
        };
        let Some(done_at) = store.completed_at(&id) else {
            continue;
        };
        let age_days = now_unix_secs.saturating_sub(done_at) / day;

        match run.status {
            RunStatus::Succeeded | RunStatus::Cancelled => {
                if age_days >= policy.completed_days {
                    purge_artifacts(&id);
                    let _ = store.delete(&id);
                    purged.push(id);
                }
            }
            RunStatus::Failed => {
                if policy.failed_days > 0 && age_days >= policy.failed_days {
                    purge_artifacts(&id);
                    let _ = store.delete(&id);
                    purged.push(id);
                } else {
                    retained_failed.push(id);
                }
            }
            _ => {}
        }
    }

    RetentionReport {
        purged,
        retained_failed,
    }
}
