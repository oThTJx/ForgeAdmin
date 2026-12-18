//! Host operational jobs (feature-gated where applicable).

pub mod system_jobs;
pub use system_jobs::{
    PgTenantProjection, PgTenantPurge, TenantProjectionJob, TenantPurgeJob, READ_MODEL_JOB,
    TENANT_PURGE_JOB,
};

#[cfg(feature = "agent-run")]
pub mod run_retention;
#[cfg(feature = "agent-run")]
pub mod run_retention_job;

#[cfg(feature = "module-assistant")]
pub mod ai_invocation_recovery;

#[cfg(feature = "agent-run")]
pub use run_retention::{run_retention_once, RunRetentionConfig, SharedRunStore};
#[cfg(feature = "agent-run")]
pub use run_retention_job::{invoke_retention, PurgeAgentRunsJob, RUN_RETENTION_JOB_NAME};

#[cfg(feature = "module-assistant")]
pub use ai_invocation_recovery::{
    recover_stale_invocations, InvocationRecoveryConfig, InvocationRecoveryReport,
    StaleInvocationStore,
};
