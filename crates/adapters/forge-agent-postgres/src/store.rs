//! PostgreSQL and in-memory Agent run / tool claim stores.

use crate::schema::SCHEMA_SQL;
use forge_contracts::agent::{
    AgentContractError, AgentContractResult, AgentRunClaim as ContractRunClaim, AgentRunState,
    AgentRunStore, AgentStreamEvent, FencingToken, PendingEffect, ToolExecutionStatus,
    VersionedStoreFuture,
};
use forge_data_postgres::PgDatabase;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::Row;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentRunClaim {
    pub run_id: String,
    pub version: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolExecutionClaim {
    pub run_id: String,
    pub tool_call_id: String,
    pub tool_name: String,
    pub arguments_hash: String,
    pub status: ToolExecutionStatus,
    pub attempt: u32,
}

fn map_err(err: impl ToString) -> AgentContractError {
    AgentContractError::Message(err.to_string())
}

fn status_str(status: ToolExecutionStatus) -> &'static str {
    match status {
        ToolExecutionStatus::Prepared => "prepared",
        ToolExecutionStatus::InFlight => "in_flight",
        ToolExecutionStatus::Succeeded => "succeeded",
        ToolExecutionStatus::Failed => "failed",
        ToolExecutionStatus::Unknown => "unknown",
        ToolExecutionStatus::Reconciled => "reconciled",
    }
}

fn parse_status(raw: &str) -> AgentContractResult<ToolExecutionStatus> {
    match raw {
        "prepared" => Ok(ToolExecutionStatus::Prepared),
        "in_flight" => Ok(ToolExecutionStatus::InFlight),
        "succeeded" => Ok(ToolExecutionStatus::Succeeded),
        "failed" => Ok(ToolExecutionStatus::Failed),
        "unknown" => Ok(ToolExecutionStatus::Unknown),
        "reconciled" => Ok(ToolExecutionStatus::Reconciled),
        other => Err(AgentContractError::Message(format!(
            "unknown tool status {other}"
        ))),
    }
}

/// In-memory store implementing the same claim protocol (CI without Postgres).
#[derive(Clone, Default)]
pub struct MemoryClaimStore {
    runs: Arc<Mutex<HashMap<String, (u64, AgentRunState)>>>,
    claims: Arc<Mutex<HashMap<(String, String), ToolExecutionClaim>>>,
}

impl MemoryClaimStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn save_claim_versioned(
        &self,
        state: &AgentRunState,
        expected: Option<u64>,
    ) -> AgentContractResult<AgentRunClaim> {
        let mut map = self.runs.lock().map_err(|_| map_err("poison"))?;
        let next = match map.get(&state.run_id) {
            None => {
                if expected.is_some_and(|v| v != 0) {
                    return Err(AgentContractError::Message("version conflict".into()));
                }
                1
            }
            Some((ver, _)) => {
                if expected.is_some_and(|e| e != *ver) {
                    return Err(AgentContractError::Message("version conflict".into()));
                }
                ver.saturating_add(1)
            }
        };
        map.insert(state.run_id.clone(), (next, state.clone()));
        Ok(AgentRunClaim {
            run_id: state.run_id.clone(),
            version: next,
        })
    }

    pub fn load_claim_versioned(
        &self,
        run_id: &str,
    ) -> AgentContractResult<Option<(AgentRunClaim, AgentRunState)>> {
        let map = self.runs.lock().map_err(|_| map_err("poison"))?;
        Ok(map.get(run_id).map(|(v, s)| {
            (
                AgentRunClaim {
                    run_id: run_id.to_string(),
                    version: *v,
                },
                s.clone(),
            )
        }))
    }

    /// INSERT ... ON CONFLICT DO NOTHING semantics for tool claims.
    pub fn claim_tool(
        &self,
        claim: ToolExecutionClaim,
    ) -> AgentContractResult<Option<ToolExecutionClaim>> {
        let mut map = self.claims.lock().map_err(|_| map_err("poison"))?;
        let key = (claim.run_id.clone(), claim.tool_call_id.clone());
        if map.contains_key(&key) {
            return Ok(None);
        }
        map.insert(key, claim.clone());
        Ok(Some(claim))
    }

    pub fn update_claim(&self, claim: ToolExecutionClaim) -> AgentContractResult<()> {
        let mut map = self.claims.lock().map_err(|_| map_err("poison"))?;
        let key = (claim.run_id.clone(), claim.tool_call_id.clone());
        if !map.contains_key(&key) {
            return Err(AgentContractError::ToolLedger(format!(
                "missing claim {}",
                claim.tool_call_id
            )));
        }
        map.insert(key, claim);
        Ok(())
    }

    pub fn recover_inflight(&self, run_id: &str) -> AgentContractResult<usize> {
        let mut map = self.claims.lock().map_err(|_| map_err("poison"))?;
        let mut n = 0;
        for ((rid, _), claim) in map.iter_mut() {
            if rid == run_id && claim.status == ToolExecutionStatus::InFlight {
                claim.status = ToolExecutionStatus::Unknown;
                n += 1;
            }
        }
        Ok(n)
    }

    pub fn get_claim(&self, run_id: &str, tool_call_id: &str) -> Option<ToolExecutionClaim> {
        self.claims
            .lock()
            .ok()?
            .get(&(run_id.to_string(), tool_call_id.to_string()))
            .cloned()
    }
}

impl AgentRunStore for MemoryClaimStore {
    fn load_versioned<'a>(
        &'a self,
        run_id: &'a str,
    ) -> VersionedStoreFuture<'a, Option<(ContractRunClaim, AgentRunState)>> {
        Box::pin(async move {
            Ok(self.load_claim_versioned(run_id)?.map(|(c, s)| {
                (
                    ContractRunClaim {
                        run_id: c.run_id,
                        version: c.version,
                    },
                    s,
                )
            }))
        })
    }

    fn save_versioned<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
    ) -> VersionedStoreFuture<'a, ContractRunClaim> {
        Box::pin(async move {
            let claim = self.save_claim_versioned(state, expected_version)?;
            Ok(ContractRunClaim {
                run_id: claim.run_id,
                version: claim.version,
            })
        })
    }

    fn save_versioned_with_events<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
        events: Vec<AgentStreamEvent>,
    ) -> VersionedStoreFuture<'a, ContractRunClaim> {
        // Base agent-run envelope only. Interactive assistant stream/outbox
        // lives in `forge_assistant::PgAssistantAgentStore`.
        let _ = events;
        self.save_versioned(state, expected_version)
    }

    fn save_fenced<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: u64,
        fencing: FencingToken,
        events: Vec<AgentStreamEvent>,
        effects: Vec<PendingEffect>,
    ) -> VersionedStoreFuture<'a, ContractRunClaim> {
        let _ = (fencing, effects);
        self.save_versioned_with_events(state, Some(expected_version), events)
    }

    fn delete<'a>(&'a self, run_id: &'a str) -> VersionedStoreFuture<'a, ()> {
        Box::pin(async move {
            self.runs
                .lock()
                .map_err(|_| map_err("poison"))?
                .remove(run_id);
            self.claims
                .lock()
                .map_err(|_| map_err("poison"))?
                .retain(|(rid, _), _| rid != run_id);
            Ok(())
        })
    }
}

/// PostgreSQL-backed Agent run store.
pub struct PgAgentRunStore {
    db: PgDatabase,
}

impl PgAgentRunStore {
    pub async fn migrate(db: PgDatabase) -> AgentContractResult<Self> {
        sqlx::raw_sql(SCHEMA_SQL)
            .execute(db.pool())
            .await
            .map_err(map_err)?;
        Ok(Self { db })
    }

    pub async fn persist_versioned(
        &self,
        state: &AgentRunState,
        expected: Option<u64>,
    ) -> AgentContractResult<AgentRunClaim> {
        let mut tx = self.db.pool().begin().await.map_err(map_err)?;
        let existing: Option<(i64,)> =
            sqlx::query_as("SELECT version FROM forge_agent_runs WHERE run_id = $1")
                .bind(&state.run_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?;

        let next = match existing {
            None => {
                if expected.is_some_and(|v| v != 0) {
                    return Err(AgentContractError::Message("version conflict".into()));
                }
                1i64
            }
            Some((ver,)) => {
                if expected.is_some_and(|e| e != ver as u64) {
                    return Err(AgentContractError::Message("version conflict".into()));
                }
                ver + 1
            }
        };

        let envelope = serde_json::to_value(state).map_err(map_err)?;
        let status = format!("{:?}", state.status).to_ascii_lowercase();
        sqlx::query(
            r#"
            INSERT INTO forge_agent_runs (run_id, conversation_id, version, status, envelope, updated_at)
            VALUES ($1, $2, $3, $4, $5, NOW())
            ON CONFLICT (run_id) DO UPDATE
              SET conversation_id = EXCLUDED.conversation_id,
                  version = EXCLUDED.version,
                  status = EXCLUDED.status,
                  envelope = EXCLUDED.envelope,
                  updated_at = NOW()
            "#,
        )
        .bind(&state.run_id)
        .bind(&state.conversation_id)
        .bind(next)
        .bind(status)
        .bind(envelope)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;

        for rec in state.tool_execution_ledger.records.values() {
            sqlx::query(
                r#"
                INSERT INTO forge_agent_tool_claims
                  (run_id, tool_call_id, tool_name, arguments_hash, status, attempt, result_or_error, updated_at)
                VALUES ($1,$2,$3,$4,$5,$6,$7,NOW())
                ON CONFLICT (run_id, tool_call_id) DO UPDATE
                  SET tool_name = EXCLUDED.tool_name,
                      arguments_hash = EXCLUDED.arguments_hash,
                      status = EXCLUDED.status,
                      attempt = EXCLUDED.attempt,
                      result_or_error = EXCLUDED.result_or_error,
                      updated_at = NOW()
                "#,
            )
            .bind(&state.run_id)
            .bind(&rec.tool_call_id)
            .bind(&rec.tool_name)
            .bind(&rec.arguments_hash)
            .bind(status_str(rec.status))
            .bind(rec.attempt as i32)
            .bind(rec.result_or_error.clone())
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        }

        tx.commit().await.map_err(map_err)?;
        Ok(AgentRunClaim {
            run_id: state.run_id.clone(),
            version: next as u64,
        })
    }

    pub async fn claim_tool(
        &self,
        claim: &ToolExecutionClaim,
    ) -> AgentContractResult<Option<ToolExecutionClaim>> {
        let row = sqlx::query(
            r#"
            INSERT INTO forge_agent_tool_claims
              (run_id, tool_call_id, tool_name, arguments_hash, status, attempt, updated_at)
            VALUES ($1,$2,$3,$4,$5,$6,NOW())
            ON CONFLICT (run_id, tool_call_id) DO NOTHING
            RETURNING run_id, tool_call_id, tool_name, arguments_hash, status, attempt
            "#,
        )
        .bind(&claim.run_id)
        .bind(&claim.tool_call_id)
        .bind(&claim.tool_name)
        .bind(&claim.arguments_hash)
        .bind(status_str(claim.status))
        .bind(claim.attempt as i32)
        .fetch_optional(self.db.pool())
        .await
        .map_err(map_err)?;

        Ok(match row {
            None => None,
            Some(r) => {
                let status: String = r.get("status");
                Some(ToolExecutionClaim {
                    run_id: r.get("run_id"),
                    tool_call_id: r.get("tool_call_id"),
                    tool_name: r.get("tool_name"),
                    arguments_hash: r.get("arguments_hash"),
                    status: parse_status(&status)?,
                    attempt: {
                        let attempt: i32 = r.get("attempt");
                        attempt as u32
                    },
                })
            }
        })
    }

    pub async fn recover_inflight(&self, run_id: &str) -> AgentContractResult<u64> {
        let res = sqlx::query(
            r#"
            UPDATE forge_agent_tool_claims
               SET status = 'unknown', updated_at = NOW()
             WHERE run_id = $1 AND status = 'in_flight'
            "#,
        )
        .bind(run_id)
        .execute(self.db.pool())
        .await
        .map_err(map_err)?;
        Ok(res.rows_affected())
    }
}

impl AgentRunStore for PgAgentRunStore {
    fn load_versioned<'a>(
        &'a self,
        run_id: &'a str,
    ) -> VersionedStoreFuture<'a, Option<(ContractRunClaim, AgentRunState)>> {
        Box::pin(async move {
            let row: Option<(i64, Value)> =
                sqlx::query_as("SELECT version, envelope FROM forge_agent_runs WHERE run_id = $1")
                    .bind(run_id)
                    .fetch_optional(self.db.pool())
                    .await
                    .map_err(map_err)?;
            match row {
                None => Ok(None),
                Some((version, envelope)) => {
                    let state: AgentRunState = serde_json::from_value(envelope).map_err(map_err)?;
                    Ok(Some((
                        ContractRunClaim {
                            run_id: run_id.to_string(),
                            version: version as u64,
                        },
                        state,
                    )))
                }
            }
        })
    }

    fn save_versioned<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
    ) -> VersionedStoreFuture<'a, ContractRunClaim> {
        Box::pin(async move {
            let claim = self.persist_versioned(state, expected_version).await?;
            Ok(ContractRunClaim {
                run_id: claim.run_id,
                version: claim.version,
            })
        })
    }

    fn save_versioned_with_events<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
        events: Vec<AgentStreamEvent>,
    ) -> VersionedStoreFuture<'a, ContractRunClaim> {
        // Envelope-only adapter; assistant events/effects use PgAssistantAgentStore.
        let _ = events;
        AgentRunStore::save_versioned(self, state, expected_version)
    }

    fn save_fenced<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: u64,
        fencing: FencingToken,
        events: Vec<AgentStreamEvent>,
        effects: Vec<PendingEffect>,
    ) -> VersionedStoreFuture<'a, ContractRunClaim> {
        let _ = (fencing, effects);
        self.save_versioned_with_events(state, Some(expected_version), events)
    }

    fn delete<'a>(&'a self, run_id: &'a str) -> VersionedStoreFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_agent_runs WHERE run_id = $1")
                .bind(run_id)
                .execute(self.db.pool())
                .await
                .map_err(map_err)?;
            Ok(())
        })
    }
}
