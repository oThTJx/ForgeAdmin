use crate::error::{LifecycleError, LifecycleResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplicationState {
    Created,
    Building,
    Built,
    Starting,
    Running,
    Stopping,
    Stopped,
    Failed,
}

impl ApplicationState {
    pub fn transition(self, to: Self) -> LifecycleResult<Self> {
        let ok = matches!(
            (self, to),
            (Self::Created, Self::Building)
                | (Self::Building, Self::Built)
                | (Self::Building, Self::Failed)
                | (Self::Built, Self::Starting)
                | (Self::Starting, Self::Running)
                | (Self::Starting, Self::Failed)
                | (Self::Running, Self::Stopping)
                | (Self::Failed, Self::Stopping)
                | (Self::Stopping, Self::Stopped)
                | (Self::Stopped, Self::Stopped) // idempotent
        );
        if ok {
            Ok(to)
        } else {
            Err(LifecycleError::InvalidTransition { from: self, to })
        }
    }
}
