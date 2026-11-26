use crate::checkpoint::{Checkpoint, Checkpointer};
use crate::error::{AgentError, AgentResult};
use crate::tool::{AgentPrincipal, ToolRegistry};
use crate::trace::{TraceEvent, TraceSink};
use forge_core::Cancellation;
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

/// Next action chosen by a planner (no real LLM in this slice).
#[derive(Debug, Clone)]
pub enum PlannedStep {
    InvokeTool { name: String, input: Value },
    Done { output: Value },
}

pub trait Planner: Send + Sync {
    fn next(&self, run_id: &str, seq: u64, history: &[StepRecord]) -> PlannedStep;
}

#[derive(Debug, Clone)]
pub struct StepRecord {
    pub seq: u64,
    pub tool: String,
    pub input: Value,
    pub output: Value,
}

#[derive(Debug, Clone)]
pub struct RunResult {
    pub run_id: String,
    pub output: Value,
    pub steps: Vec<StepRecord>,
}

pub struct AgentRunner {
    tools: ToolRegistry,
    checkpointer: Arc<dyn Checkpointer>,
    trace: Arc<dyn TraceSink>,
    /// Max tool steps before forced stop.
    max_steps: u64,
}

impl AgentRunner {
    pub fn new(
        tools: ToolRegistry,
        checkpointer: Arc<dyn Checkpointer>,
        trace: Arc<dyn TraceSink>,
    ) -> Self {
        Self {
            tools,
            checkpointer,
            trace,
            max_steps: 32,
        }
    }

    pub fn max_steps(mut self, n: u64) -> Self {
        self.max_steps = n;
        self
    }

    pub async fn run(
        &self,
        principal: &AgentPrincipal,
        cancel: &Cancellation,
        planner: &dyn Planner,
    ) -> AgentResult<RunResult> {
        let run_id = Uuid::new_v4().to_string();
        self.trace.emit(TraceEvent::RunStarted {
            run_id: run_id.clone(),
        });

        // Turn-level child token.
        let turn = cancel.child();
        let mut history: Vec<StepRecord> = Vec::new();
        let mut seq = 0u64;

        // Resume from checkpoint if present for a resumed run — MVP uses fresh id;
        // recovery API below uses explicit run_id.
        let output = self
            .loop_until_done(principal, &turn, planner, &run_id, &mut seq, &mut history)
            .await;

        match &output {
            Ok(_) => self.trace.emit(TraceEvent::RunFinished {
                run_id: run_id.clone(),
            }),
            Err(AgentError::Cancelled) => self.trace.emit(TraceEvent::Cancelled {
                run_id: run_id.clone(),
            }),
            _ => {}
        }

        Ok(RunResult {
            run_id,
            output: output?,
            steps: history,
        })
    }

    /// Resume from last checkpoint; never replays completed seq (ADR-009 #4).
    pub async fn resume(
        &self,
        principal: &AgentPrincipal,
        cancel: &Cancellation,
        planner: &dyn Planner,
        run_id: &str,
        completed: Vec<StepRecord>,
    ) -> AgentResult<RunResult> {
        let turn = cancel.child();
        let mut history = completed;
        let mut seq = history.last().map(|s| s.seq + 1).unwrap_or(0);
        self.trace.emit(TraceEvent::RunStarted {
            run_id: run_id.to_string(),
        });
        let output = self
            .loop_until_done(principal, &turn, planner, run_id, &mut seq, &mut history)
            .await?;
        self.trace.emit(TraceEvent::RunFinished {
            run_id: run_id.to_string(),
        });
        Ok(RunResult {
            run_id: run_id.to_string(),
            output,
            steps: history,
        })
    }

    async fn loop_until_done(
        &self,
        principal: &AgentPrincipal,
        turn: &Cancellation,
        planner: &dyn Planner,
        run_id: &str,
        seq: &mut u64,
        history: &mut Vec<StepRecord>,
    ) -> AgentResult<Value> {
        loop {
            if turn.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if *seq >= self.max_steps {
                return Err(AgentError::Message("max steps exceeded".into()));
            }

            match planner.next(run_id, *seq, history) {
                PlannedStep::Done { output } => {
                    self.checkpointer.put(Checkpoint {
                        run_id: run_id.to_string(),
                        seq: *seq,
                        payload: json!({ "status": "done", "output": output }),
                    })?;
                    return Ok(output);
                }
                PlannedStep::InvokeTool { name, input } => {
                    // Step-level grandchild token.
                    let step_cancel = turn.child();
                    self.trace.emit(TraceEvent::StepStarted {
                        run_id: run_id.to_string(),
                        seq: *seq,
                        tool: name.clone(),
                    });

                    match self
                        .tools
                        .can_invoke(principal, &name)
                    {
                        forge_core::AuthorizationDecision::Allow => {}
                        forge_core::AuthorizationDecision::Deny { reason_code } => {
                            self.trace.emit(TraceEvent::ToolDenied {
                                run_id: run_id.to_string(),
                                tool: name,
                                reason: reason_code,
                            });
                            return Err(AgentError::ToolDenied(reason_code));
                        }
                    }

                    let invoke = self
                        .tools
                        .invoke(principal, &step_cancel, &name, input.clone())
                        .await;

                    match invoke {
                        Ok((_def, output)) => {
                            self.trace.emit(TraceEvent::StepFinished {
                                run_id: run_id.to_string(),
                                seq: *seq,
                                tool: name.clone(),
                            });
                            history.push(StepRecord {
                                seq: *seq,
                                tool: name,
                                input,
                                output: output.clone(),
                            });
                            self.checkpointer.put(Checkpoint {
                                run_id: run_id.to_string(),
                                seq: *seq,
                                payload: json!({
                                    "status": "step",
                                    "tool": history.last().map(|s| s.tool.clone()),
                                    "output": output,
                                }),
                            })?;
                            *seq += 1;
                        }
                        Err(AgentError::Cancelled) => return Err(AgentError::Cancelled),
                        Err(e) => {
                            // Non-idempotent: do not auto-retry (ADR-009 #3).
                            let idempotent = self
                                .tools
                                .get(&name)
                                .map(|t| t.def.idempotent)
                                .unwrap_or(false);
                            if !idempotent {
                                return Err(e);
                            }
                            // Idempotent tools: still single attempt in this slice;
                            // flag exists so callers/tests can assert policy.
                            return Err(e);
                        }
                    }
                }
            }
        }
    }
}

/// Scripted planner for tests — emits a fixed sequence then Done.
pub struct ScriptPlanner {
    steps: Vec<PlannedStep>,
}

impl ScriptPlanner {
    pub fn new(steps: Vec<PlannedStep>) -> Self {
        Self { steps }
    }
}

impl Planner for ScriptPlanner {
    fn next(&self, _run_id: &str, seq: u64, _history: &[StepRecord]) -> PlannedStep {
        self.steps
            .get(seq as usize)
            .cloned()
            .unwrap_or(PlannedStep::Done {
                output: json!(null),
            })
    }
}
