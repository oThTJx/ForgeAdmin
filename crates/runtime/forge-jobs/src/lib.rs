//! Jobs capability (ADR-011 / ADR-017 / ADR-018). Optional — Kernel does not depend on this crate.
//!
//! Background entry point sharing Kernel cancellation / context semantics.
//! No Web / Admin / Agent dependency.
//!
//! - feature `postgres`: [`PgJobQueue`]

mod actor;
mod contribution;
mod error;
mod job;
mod queue;
mod schedule;
mod worker;

#[cfg(feature = "postgres")]
mod postgres;

pub use actor::JobActor;
pub use contribution::{JobHandlerContribution, JobHandlerEntry};
pub use error::{JobError, JobResult};
pub use forge_contracts::jobs::{EnqueueOptions, EnqueueResult, JobPriority};
pub use job::{
    JobDefinition, JobFuture, JobHandler, JobInvokeContext, JobPrincipal, JobRegistry,
    RegisteredJob,
};
pub use queue::{
    retry_backoff_secs, Claim, ClaimedJob, DeadLetter, FileJobQueue, JobEnvelope, JobOutcome,
    JobQueue, JobQueueFuture, JobQueueStats, MemoryJobQueue,
};
pub use schedule::{
    parse_timezone, CronSchedule, MisfirePolicy, ScheduleSpec, NEXT_FIRE_HORIZON_DAYS,
};
pub use worker::{FnJobActorValidator, JobActorValidator, JobWorker};

#[cfg(feature = "postgres")]
pub use postgres::{PgJobQueue, SCHEMA_SQL as PG_JOBS_SCHEMA_SQL};
