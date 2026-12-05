//! Local (in-process) run executor with checkpointed retries.

use std::collections::HashSet;
use std::sync::Arc;

use forge_contracts::run::{AgentRun, NewRun, RunError, RunId, RunStatus, RunStore};
use forge_kernel::core::{ActorKind, ModuleContext};
use serde_json::{json, Value};

use crate::step::{step_idempotency_key, RunStep, StepError, StepOutput};

const MAX_ATTEMPTS: u32 = 3;

#[derive(Debug, thiserror::Error)]
pub enum RunnerError {
    #[error(transparent)]
    Store(#[from] RunError),
    #[error("step: {0}")]
    Step(#[from] StepError),
    #[error("invalid: {0}")]
    Invalid(String),
}

pub struct LocalRunner {
    pub store: Arc<dyn RunStore>,
    pub steps: Vec<Arc<dyn RunStep>>,
    /// Completed step names (persisted across simulated restarts via store checkpoint).
    completed: std::sync::Mutex<HashSet<String>>,
}

impl LocalRunner {
    pub fn new(store: Arc<dyn RunStore>, steps: Vec<Arc<dyn RunStep>>) -> Self {
        Self {
            store,
            steps,
            completed: std::sync::Mutex::new(HashSet::new()),
        }
    }

    /// Restore completed-step set from a prior checkpoint projection.
    pub fn restore_completed(&self, names: impl IntoIterator<Item = String>) {
        let mut g = self.completed.lock().expect("poison");
        g.extend(names);
    }

    pub fn create(&self, new: NewRun) -> Result<RunId, RunnerError> {
        Ok(self.store.create(new)?)
    }

    pub async fn run(&self, id: &RunId) -> Result<AgentRun, RunnerError> {
        let run = self.store.load(id)?;
        if run.status == RunStatus::Pending {
            self.store
                .transition(id, RunStatus::Pending, RunStatus::Running)?;
        } else if run.status != RunStatus::Running && run.status != RunStatus::WaitingReview {
            return Err(RunnerError::Invalid(format!(
                "cannot run from {:?}",
                run.status
            )));
        }

        let mut input = run.input.clone();
        let ctx = ModuleContext {
            identity: run.created_by.clone(),
            tenant: run.tenant.clone(),
            trace_id: id.0.clone(),
            actor: ActorKind::Agent,
        };

        for (idx, step) in self.steps.iter().enumerate() {
            let name = step.name().to_string();
            if self.completed.lock().expect("poison").contains(&name) {
                continue;
            }

            let output = self
                .execute_with_retry(id, step.as_ref(), &ctx, input.clone())
                .await?;
            let step_no = (idx as u32) + 1;
            self.store.checkpoint(
                id,
                step_no,
                json!({
                    "step": name,
                    "output": output.output.clone(),
                    "idempotency_keys": (1..=MAX_ATTEMPTS)
                        .map(|a| step_idempotency_key(&id.0, &name, a))
                        .collect::<Vec<_>>(),
                }),
            )?;
            self.completed.lock().expect("poison").insert(name);
            input = output.output;
            if output.next.as_deref() == Some("review") {
                self.store
                    .transition(id, RunStatus::Running, RunStatus::WaitingReview)?;
                return Ok(self.store.load(id)?);
            }
        }

        let current = self.store.load(id)?;
        if current.status == RunStatus::Running {
            self.store
                .transition(id, RunStatus::Running, RunStatus::Succeeded)?;
        }
        Ok(self.store.load(id)?)
    }

    async fn execute_with_retry(
        &self,
        id: &RunId,
        step: &dyn RunStep,
        ctx: &ModuleContext,
        input: Value,
    ) -> Result<StepOutput, RunnerError> {
        let mut last = StepError::Fatal("no attempt".into());
        for attempt in 1..=MAX_ATTEMPTS {
            let _key = step_idempotency_key(&id.0, step.name(), attempt);
            match step.execute(ctx, input.clone()).await {
                Ok(out) => return Ok(out),
                Err(StepError::Transient(msg)) => {
                    last = StepError::Transient(msg);
                }
                Err(fatal) => return Err(RunnerError::Step(fatal)),
            }
        }
        Err(RunnerError::Step(last))
    }
}
