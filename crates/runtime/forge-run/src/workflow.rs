//! Map RunSteps onto forge-workflow activities (Plan 5 Task 3).
//!
//! The workflow engine owns transitions; [`RunStore`] is a projection.

use std::collections::HashSet;
use std::sync::Arc;

use forge_contracts::run::{NewRun, RunError, RunId, RunStatus, RunStore};
use forge_contracts::workflow::{
    ActivityDefinition, ActivityInvocation, IdempotencyClass, StartWorkflow, WorkflowDefinition,
    WorkflowEngine, WorkflowError,
};
use forge_kernel::core::{ActorKind, ModuleContext};
use serde_json::{json, Value};

use crate::step::{step_idempotency_key, RunStep, StepError};

#[derive(Debug, thiserror::Error)]
pub enum RunWorkflowError {
    #[error(transparent)]
    Store(#[from] RunError),
    #[error(transparent)]
    Workflow(#[from] WorkflowError),
    #[error(transparent)]
    Step(#[from] StepError),
    #[error("{0}")]
    Other(String),
}

/// Drives a durable run through a [`WorkflowEngine`], projecting status into [`RunStore`].
pub struct RunWorkflow {
    pub store: Arc<dyn RunStore>,
    pub engine: Arc<dyn WorkflowEngine>,
    pub steps: Vec<Arc<dyn RunStep>>,
    pub definition_id: String,
    pub task_queue: String,
    /// Completed activity idempotency keys (survives simulated workflow retry).
    done_keys: std::sync::Mutex<HashSet<String>>,
}

impl RunWorkflow {
    pub fn new(
        store: Arc<dyn RunStore>,
        engine: Arc<dyn WorkflowEngine>,
        steps: Vec<Arc<dyn RunStep>>,
    ) -> Self {
        Self {
            store,
            engine,
            steps,
            definition_id: "forge.agent_run".into(),
            task_queue: "agent-run".into(),
            done_keys: std::sync::Mutex::new(HashSet::new()),
        }
    }

    pub fn register_definition(&self) -> Result<(), RunWorkflowError> {
        let mut def = WorkflowDefinition::new(&self.definition_id, &self.task_queue);
        for step in &self.steps {
            def = def.activity(
                ActivityDefinition::new(step.name(), IdempotencyClass::ExactlyOnce).with_retry(3),
            );
        }
        self.engine.register(def)?;
        Ok(())
    }

    pub async fn start(&self, new: NewRun) -> Result<RunId, RunWorkflowError> {
        let id = self.store.create(new)?;
        self.engine
            .start(StartWorkflow {
                workflow_id: id.0.clone(),
                definition_id: self.definition_id.clone(),
                input: json!({"run_id": id.0}),
                search_attributes: Default::default(),
            })
            .await?;
        self.store
            .transition(&id, RunStatus::Pending, RunStatus::Running)?;
        Ok(id)
    }

    /// Mark a step as already completed (workflow retry after crash).
    pub fn mark_step_done(&self, run_id: &str, step: &str) {
        let key = step_idempotency_key(run_id, step, 1);
        self.done_keys.lock().expect("poison").insert(key);
    }

    /// Execute all steps as workflow activities. Safe under workflow retry:
    /// completed idempotency keys are not re-executed.
    pub async fn drive_to_completion(&self, id: &RunId) -> Result<(), RunWorkflowError> {
        let run = self.store.load(id)?;
        if run.status == RunStatus::Succeeded {
            return Ok(());
        }
        if run.status != RunStatus::Running {
            return Err(RunWorkflowError::Other(format!(
                "drive requires Running, have {:?}",
                run.status
            )));
        }
        let ctx = ModuleContext {
            identity: run.created_by.clone(),
            tenant: run.tenant.clone(),
            trace_id: id.0.clone(),
            actor: ActorKind::Agent,
        };
        let mut input = run.input.clone();

        for (idx, step) in self.steps.iter().enumerate() {
            let key = step_idempotency_key(&id.0, step.name(), 1);
            let already = self.done_keys.lock().expect("poison").contains(&key);
            let invocation = ActivityInvocation {
                activity: step.name().into(),
                attempt: 1,
                input: input.clone(),
                idempotency_key: Some(key.clone()),
            };
            // Always record the activity on the engine (workflow projection).
            self.engine.invoke_activity(&id.0, invocation).await?;

            if already {
                continue;
            }

            let out = step.execute(&ctx, input.clone()).await?;
            self.store.checkpoint(
                id,
                (idx as u32) + 1,
                json!({
                    "step": step.name(),
                    "output": out.output.clone(),
                    "idempotency_key": key,
                }),
            )?;
            self.done_keys.lock().expect("poison").insert(key);
            input = out.output;
        }

        let current = self.store.load(id)?;
        if current.status == RunStatus::Running {
            self.store
                .transition(id, RunStatus::Running, RunStatus::Succeeded)?;
        }
        self.engine
            .complete(&id.0, Value::Object(Default::default()))
            .await?;
        Ok(())
    }

    pub fn activity_count_hint(&self) -> usize {
        self.steps.len()
    }
}
