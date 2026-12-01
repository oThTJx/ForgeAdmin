//! Process roles for API / Worker / Scheduler process separation.

use std::fmt;
use std::str::FromStr;
use thiserror::Error;

/// Which subsystems a Forge process should start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessRole {
    Api,
    Worker,
    Scheduler,
    ApiWorker,
    WorkerScheduler,
    All,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProcessRoleError {
    #[error("unknown process role `{0}`; expected one of: api, worker, scheduler, api+worker, worker+scheduler, all")]
    Unknown(String),
}

impl ProcessRole {
    pub const VALID: &'static [&'static str] = &[
        "api",
        "worker",
        "scheduler",
        "api+worker",
        "worker+scheduler",
        "all",
    ];

    pub fn starts_http(self) -> bool {
        matches!(self, Self::Api | Self::ApiWorker | Self::All)
    }

    pub fn starts_workers(self) -> bool {
        matches!(
            self,
            Self::Worker | Self::ApiWorker | Self::WorkerScheduler | Self::All
        )
    }

    pub fn starts_scheduler(self) -> bool {
        matches!(self, Self::Scheduler | Self::WorkerScheduler | Self::All)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Worker => "worker",
            Self::Scheduler => "scheduler",
            Self::ApiWorker => "api+worker",
            Self::WorkerScheduler => "worker+scheduler",
            Self::All => "all",
        }
    }
}

impl fmt::Display for ProcessRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ProcessRole {
    type Err = ProcessRoleError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "api" => Ok(Self::Api),
            "worker" => Ok(Self::Worker),
            "scheduler" => Ok(Self::Scheduler),
            "api+worker" | "api-worker" | "api_worker" => Ok(Self::ApiWorker),
            "worker+scheduler" | "worker-scheduler" | "worker_scheduler" => {
                Ok(Self::WorkerScheduler)
            }
            "all" => Ok(Self::All),
            other => Err(ProcessRoleError::Unknown(other.to_string())),
        }
    }
}

/// Concrete startup plan derived from a [`ProcessRole`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeRolePlan {
    pub http: bool,
    pub workers: bool,
    pub scheduler: bool,
}

impl RuntimeRolePlan {
    pub fn for_role(role: ProcessRole) -> Self {
        Self {
            http: role.starts_http(),
            workers: role.starts_workers(),
            scheduler: role.starts_scheduler(),
        }
    }
}
