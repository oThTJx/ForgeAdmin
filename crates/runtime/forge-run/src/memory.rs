//! In-memory RunStore for tests and local runner.

use std::collections::HashMap;
use std::sync::Mutex;

use forge_contracts::run::{AgentRun, NewRun, RunError, RunId, RunStatus, RunStore};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Default)]
pub struct MemoryRunStore {
    runs: Mutex<HashMap<String, AgentRun>>,
    by_idem: Mutex<HashMap<String, String>>,
}

impl MemoryRunStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl RunStore for MemoryRunStore {
    fn create(&self, run: NewRun) -> Result<RunId, RunError> {
        if let Some(key) = &run.idempotency_key {
            let mut map = self.by_idem.lock().expect("poison");
            if let Some(existing) = map.get(key) {
                return Ok(RunId(existing.clone()));
            }
            let id = Uuid::new_v4().to_string();
            map.insert(key.clone(), id.clone());
            drop(map);
            let agent = AgentRun {
                id: RunId(id.clone()),
                kind: run.kind,
                status: RunStatus::Pending,
                input: run.input,
                current_step: 0,
                artifacts: Vec::new(),
                created_by: run.created_by,
                tenant: run.tenant,
                last_checkpoint: None,
            };
            self.runs
                .lock()
                .expect("poison")
                .insert(id.clone(), agent);
            return Ok(RunId(id));
        }

        let id = Uuid::new_v4().to_string();
        let agent = AgentRun {
            id: RunId(id.clone()),
            kind: run.kind,
            status: RunStatus::Pending,
            input: run.input,
            current_step: 0,
            artifacts: Vec::new(),
            created_by: run.created_by,
            tenant: run.tenant,
            last_checkpoint: None,
        };
        self.runs.lock().expect("poison").insert(id.clone(), agent);
        Ok(RunId(id))
    }

    fn load(&self, id: &RunId) -> Result<AgentRun, RunError> {
        self.runs
            .lock()
            .expect("poison")
            .get(&id.0)
            .cloned()
            .ok_or(RunError::NotFound)
    }

    fn transition(
        &self,
        id: &RunId,
        expected: RunStatus,
        next: RunStatus,
    ) -> Result<(), RunError> {
        crate::state::assert_transition(expected, next)?;
        let mut guard = self.runs.lock().expect("poison");
        let run = guard.get_mut(&id.0).ok_or(RunError::NotFound)?;
        if run.status != expected {
            return Err(RunError::Conflict(format!(
                "expected {expected:?}, have {:?}",
                run.status
            )));
        }
        run.status = next;
        Ok(())
    }

    fn checkpoint(&self, id: &RunId, step: u32, output: Value) -> Result<(), RunError> {
        let mut guard = self.runs.lock().expect("poison");
        let run = guard.get_mut(&id.0).ok_or(RunError::NotFound)?;
        run.current_step = step;
        run.last_checkpoint = Some(output);
        Ok(())
    }
}
