//! In-memory [`WorkflowEngine`] for contract conformance.

use crate::WorkflowResult;
use forge_contracts::workflow::{
    ActivityDefinition, ActivityInvocation, IdempotencyClass, StartWorkflow, WorkflowDefinition,
    WorkflowEngine, WorkflowError, WorkflowFuture, WorkflowHandle, WorkflowSignal, WorkflowStatus,
};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use uuid::Uuid;

#[derive(Debug, Clone)]
struct Instance {
    handle: WorkflowHandle,
    signals: Vec<WorkflowSignal>,
    activities: Vec<ActivityInvocation>,
    definition_id: String,
}

/// Process-local workflow engine used by contract tests and light hosts.
#[derive(Default)]
pub struct MemoryWorkflowEngine {
    definitions: Mutex<HashMap<String, WorkflowDefinition>>,
    instances: Mutex<HashMap<String, Instance>>,
}

impl MemoryWorkflowEngine {
    pub fn new() -> Self {
        Self::default()
    }

    fn with_instance_mut<R>(
        &self,
        workflow_id: &str,
        f: impl FnOnce(&mut Instance, &WorkflowDefinition) -> WorkflowResult<R>,
    ) -> WorkflowResult<R> {
        let defs = self.definitions.lock().expect("poison");
        let mut instances = self.instances.lock().expect("poison");
        let instance = instances
            .get_mut(workflow_id)
            .ok_or_else(|| WorkflowError::NotFound(workflow_id.to_string()))?;
        let def = defs
            .get(&instance.definition_id)
            .ok_or_else(|| WorkflowError::UnknownDefinition(instance.definition_id.clone()))?;
        f(instance, def)
    }
}

impl WorkflowEngine for MemoryWorkflowEngine {
    fn register(&self, definition: WorkflowDefinition) -> Result<(), WorkflowError> {
        definition.validate()?;
        self.definitions
            .lock()
            .expect("poison")
            .insert(definition.id.clone(), definition);
        Ok(())
    }

    fn start<'a>(&'a self, request: StartWorkflow) -> WorkflowFuture<'a, WorkflowHandle> {
        Box::pin(async move {
            let defs = self.definitions.lock().expect("poison");
            let def = defs
                .get(&request.definition_id)
                .ok_or_else(|| WorkflowError::UnknownDefinition(request.definition_id.clone()))?
                .clone();
            drop(defs);

            let mut instances = self.instances.lock().expect("poison");
            if instances.contains_key(&request.workflow_id) {
                return Err(WorkflowError::AlreadyExists(request.workflow_id));
            }
            let handle = WorkflowHandle {
                workflow_id: request.workflow_id.clone(),
                run_id: Uuid::new_v4().to_string(),
                definition_id: def.id.clone(),
                status: WorkflowStatus::Running,
                result: None,
                error: None,
            };
            instances.insert(
                request.workflow_id,
                Instance {
                    handle: handle.clone(),
                    signals: Vec::new(),
                    activities: Vec::new(),
                    definition_id: def.id,
                },
            );
            let _ = request.input;
            Ok(handle)
        })
    }

    fn status<'a>(&'a self, workflow_id: &'a str) -> WorkflowFuture<'a, WorkflowHandle> {
        Box::pin(async move {
            let instances = self.instances.lock().expect("poison");
            instances
                .get(workflow_id)
                .map(|i| i.handle.clone())
                .ok_or_else(|| WorkflowError::NotFound(workflow_id.to_string()))
        })
    }

    fn signal<'a>(
        &'a self,
        workflow_id: &'a str,
        signal: WorkflowSignal,
    ) -> WorkflowFuture<'a, WorkflowHandle> {
        Box::pin(async move {
            self.with_instance_mut(workflow_id, |instance, _| {
                if instance.handle.status != WorkflowStatus::Running {
                    return Err(WorkflowError::NotRunning(workflow_id.to_string()));
                }
                instance.signals.push(signal);
                Ok(instance.handle.clone())
            })
        })
    }

    fn cancel<'a>(&'a self, workflow_id: &'a str) -> WorkflowFuture<'a, WorkflowHandle> {
        Box::pin(async move {
            self.with_instance_mut(workflow_id, |instance, _| {
                if instance.handle.status != WorkflowStatus::Running {
                    return Err(WorkflowError::NotRunning(workflow_id.to_string()));
                }
                instance.handle.status = WorkflowStatus::Canceled;
                Ok(instance.handle.clone())
            })
        })
    }

    fn complete<'a>(
        &'a self,
        workflow_id: &'a str,
        result: Value,
    ) -> WorkflowFuture<'a, WorkflowHandle> {
        Box::pin(async move {
            self.with_instance_mut(workflow_id, |instance, _| {
                if instance.handle.status != WorkflowStatus::Running {
                    return Err(WorkflowError::NotRunning(workflow_id.to_string()));
                }
                instance.handle.status = WorkflowStatus::Completed;
                instance.handle.result = Some(result);
                Ok(instance.handle.clone())
            })
        })
    }

    fn fail<'a>(
        &'a self,
        workflow_id: &'a str,
        error: String,
    ) -> WorkflowFuture<'a, WorkflowHandle> {
        Box::pin(async move {
            self.with_instance_mut(workflow_id, |instance, _| {
                if instance.handle.status != WorkflowStatus::Running {
                    return Err(WorkflowError::NotRunning(workflow_id.to_string()));
                }
                instance.handle.status = WorkflowStatus::Failed;
                instance.handle.error = Some(error);
                Ok(instance.handle.clone())
            })
        })
    }

    fn invoke_activity<'a>(
        &'a self,
        workflow_id: &'a str,
        invocation: ActivityInvocation,
    ) -> WorkflowFuture<'a, ActivityInvocation> {
        Box::pin(async move {
            self.with_instance_mut(workflow_id, |instance, def| {
                if instance.handle.status != WorkflowStatus::Running {
                    return Err(WorkflowError::NotRunning(workflow_id.to_string()));
                }
                let activity = def
                    .activity_named(&invocation.activity)
                    .ok_or_else(|| WorkflowError::UnknownActivity(invocation.activity.clone()))?;
                validate_activity_attempt(activity, &invocation)?;
                instance.activities.push(invocation.clone());
                Ok(invocation)
            })
        })
    }
}

pub(crate) fn validate_activity_attempt(
    activity: &ActivityDefinition,
    invocation: &ActivityInvocation,
) -> Result<(), WorkflowError> {
    if invocation.attempt == 0 {
        return Err(WorkflowError::ActivityRejected(
            activity.name.clone(),
            "attempt must be >= 1".into(),
        ));
    }
    if invocation.attempt > 1 {
        if !activity.retry_enabled || activity.idempotency == IdempotencyClass::None {
            return Err(WorkflowError::ActivityRejected(
                activity.name.clone(),
                "retry requires an idempotent activity".into(),
            ));
        }
        if activity.idempotency == IdempotencyClass::ExactlyOnce
            && invocation
                .idempotency_key
                .as_ref()
                .map(|s| s.is_empty())
                .unwrap_or(true)
        {
            return Err(WorkflowError::ActivityRejected(
                activity.name.clone(),
                "exactly_once activities require an idempotency_key".into(),
            ));
        }
    }
    if invocation.attempt > activity.max_attempts {
        return Err(WorkflowError::ActivityRejected(
            activity.name.clone(),
            format!(
                "attempt {} exceeds max_attempts {}",
                invocation.attempt, activity.max_attempts
            ),
        ));
    }
    Ok(())
}
