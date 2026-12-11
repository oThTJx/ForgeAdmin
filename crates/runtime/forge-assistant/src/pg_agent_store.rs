//! PostgreSQL `AssistantAgentStore` (product durable path).

#![cfg(feature = "postgres")]

use std::time::{SystemTime, UNIX_EPOCH};

use forge_contracts::agent::{
    AgentContractError, AgentRole, AgentRunState, EffectStatus, ModelAttempt, ModelAttemptStatus,
    ModelAttemptStore, PendingEffect, VersionedStoreFuture,
};
use forge_contracts::capability::TenantScope;
use forge_data::{Executor, Statement, Transaction, Value as DataValue};
use forge_data_postgres::PgDatabase;
use forge_kernel::core::TenantId;
use serde_json::Value;

use crate::agent_store::{
    AssistantAgentStore, AssistantFeedback, AssistantFeedbackEvalRow, AssistantMessage,
    AssistantRunEvent, AssistantRunEventKind, AssistantStoreError, AssistantStoreFuture,
    AssistantThread, RunLease,
};
use crate::profile::Audience;

fn map_err(err: impl ToString) -> AssistantStoreError {
    AssistantStoreError::Storage(err.to_string())
}

async fn pg_notify_run_wake(db: &PgDatabase, run_id: &str) -> Result<(), AssistantStoreError> {
    db.execute(Statement::new(
        "SELECT pg_notify('assistant_run_wake', $1)",
        vec![DataValue::String(run_id.into())],
    ))
    .await
    .map_err(map_err)?;
    Ok(())
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn truncate_summary(text: &str) -> String {
    const MAX: usize = 160;
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= MAX {
        return trimmed.to_string();
    }
    trimmed.chars().take(MAX).collect::<String>() + "…"
}

fn tenant_id_str(tenant: &TenantScope) -> Option<String> {
    tenant.as_tenant_id().map(|id| id.as_str().to_string())
}

fn parse_tenant(
    raw: Option<&DataValue>,
    scope_key: &str,
) -> Result<TenantScope, AssistantStoreError> {
    match raw {
        None | Some(DataValue::Null) if scope_key == "single-tenant" => {
            Ok(TenantScope::SingleTenant)
        }
        None | Some(DataValue::Null) => scope_key
            .strip_prefix("tenant:")
            .ok_or_else(|| {
                AssistantStoreError::Storage(format!(
                    "tenant_id missing for non-single scope `{scope_key}`"
                ))
            })
            .and_then(|rest| {
                TenantId::new(rest)
                    .map(TenantScope::Tenant)
                    .map_err(|e| AssistantStoreError::Storage(e.to_string()))
            }),
        Some(DataValue::String(s)) => {
            let tenant_id = s.trim();
            if tenant_id.is_empty() {
                return Err(AssistantStoreError::Storage(
                    "empty tenant_id for tenant-scoped row".into(),
                ));
            }
            let scope = TenantScope::Tenant(
                TenantId::new(tenant_id)
                    .map_err(|e| AssistantStoreError::Storage(e.to_string()))?,
            );
            if scope.scope_key() != scope_key {
                return Err(AssistantStoreError::Storage(format!(
                    "tenant_id `{tenant_id}` does not match scope `{scope_key}`"
                )));
            }
            Ok(scope)
        }
        _ => Err(AssistantStoreError::Storage("invalid tenant_id".into())),
    }
}

fn row_str(row: &forge_data::Row, key: &str) -> Result<String, AssistantStoreError> {
    match row.get(key) {
        Some(DataValue::String(s)) => Ok(s.clone()),
        Some(DataValue::Null) | None => Ok(String::new()),
        other => Err(AssistantStoreError::Storage(format!(
            "expected string {key}, got {other:?}"
        ))),
    }
}

fn row_i64(row: &forge_data::Row, key: &str) -> Result<i64, AssistantStoreError> {
    match row.get(key) {
        Some(DataValue::I64(n)) => Ok(*n),
        Some(DataValue::Null) | None => Ok(0),
        other => Err(AssistantStoreError::Storage(format!(
            "expected i64 {key}, got {other:?}"
        ))),
    }
}

fn row_bool(row: &forge_data::Row, key: &str) -> Result<bool, AssistantStoreError> {
    match row.get(key) {
        Some(DataValue::Bool(b)) => Ok(*b),
        Some(DataValue::Null) | None => Ok(false),
        other => Err(AssistantStoreError::Storage(format!(
            "expected bool {key}, got {other:?}"
        ))),
    }
}

fn row_json(row: &forge_data::Row, key: &str) -> Result<Value, AssistantStoreError> {
    match row.get(key) {
        Some(DataValue::Json(v)) => Ok(v.clone()),
        Some(DataValue::String(s)) => {
            serde_json::from_str(s).map_err(|e| AssistantStoreError::Storage(e.to_string()))
        }
        Some(DataValue::Null) | None => Ok(Value::Null),
        other => Err(AssistantStoreError::Storage(format!(
            "expected json {key}, got {other:?}"
        ))),
    }
}

fn row_opt_str(row: &forge_data::Row, key: &str) -> Option<String> {
    match row.get(key) {
        Some(DataValue::String(s)) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

fn parse_audience(raw: &str) -> Result<Audience, AssistantStoreError> {
    match raw {
        "operator" => Ok(Audience::Operator),
        "customer" => Ok(Audience::Customer),
        other => Err(AssistantStoreError::Storage(format!(
            "unknown audience {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tenant_scope_must_be_consistent_with_tenant_id() {
        assert!(matches!(
            parse_tenant(None, "tenant:acme"),
            Ok(TenantScope::Tenant(id)) if id.as_str() == "acme"
        ));
        assert!(parse_tenant(None, "unexpected-scope").is_err());
        assert!(parse_tenant(Some(&DataValue::String(String::new())), "single-tenant").is_err());
    }
}

fn parse_run_status(raw: &str) -> Option<forge_contracts::agent::AgentRunStatus> {
    use forge_contracts::agent::AgentRunStatus;
    match raw.to_ascii_lowercase().as_str() {
        "running" => Some(AgentRunStatus::Running),
        "awaitingmodel" | "awaiting_model" => Some(AgentRunStatus::AwaitingModel),
        "awaitingtools" | "awaiting_tools" => Some(AgentRunStatus::AwaitingTools),
        "awaitingapproval" | "awaiting_approval" => Some(AgentRunStatus::AwaitingApproval),
        "outcomeunknown" | "outcome_unknown" => Some(AgentRunStatus::OutcomeUnknown),
        "done" => Some(AgentRunStatus::Done),
        "failed" => Some(AgentRunStatus::Failed),
        "cancelled" => Some(AgentRunStatus::Cancelled),
        _ => None,
    }
}

fn parse_role(raw: &str) -> Result<AgentRole, AssistantStoreError> {
    match raw {
        "system" => Ok(AgentRole::System),
        "user" => Ok(AgentRole::User),
        "assistant" => Ok(AgentRole::Assistant),
        "tool" => Ok(AgentRole::Tool),
        other => Err(AssistantStoreError::Storage(format!(
            "unknown role {other}"
        ))),
    }
}

fn role_str(role: AgentRole) -> &'static str {
    match role {
        AgentRole::System => "system",
        AgentRole::User => "user",
        AgentRole::Assistant => "assistant",
        AgentRole::Tool => "tool",
    }
}

fn effect_status_str(status: EffectStatus) -> &'static str {
    match status {
        EffectStatus::Pending => "pending",
        EffectStatus::InFlight => "in_flight",
        EffectStatus::Succeeded => "succeeded",
        EffectStatus::Failed => "failed",
        EffectStatus::Unknown => "unknown",
    }
}

fn attempt_status_str(status: ModelAttemptStatus) -> &'static str {
    match status {
        ModelAttemptStatus::InFlight => "in_flight",
        ModelAttemptStatus::Completed => "completed",
        ModelAttemptStatus::Interrupted => "interrupted",
        ModelAttemptStatus::Failed => "failed",
    }
}

/// PostgreSQL-backed assistant thread/run/event store.
#[derive(Clone)]
pub struct PgAssistantAgentStore {
    db: PgDatabase,
}

impl PgAssistantAgentStore {
    pub fn new(db: &PgDatabase) -> Self {
        Self { db: db.clone() }
    }

    async fn load_thread_row(
        &self,
        actor_user_id: &str,
        scope_key: &str,
        audience: Audience,
        conversation_id: &str,
    ) -> Result<Option<AssistantThread>, AssistantStoreError> {
        let rows = self
            .db
            .fetch_all(Statement::new(
                r#"
                SELECT conversation_id, actor_user_id, tenant_id, scope_key, audience,
                       summary, active_run_id, version, deleted_at_unix,
                       EXTRACT(EPOCH FROM updated_at)::bigint AS updated_at_unix
                  FROM assistant_thread
                 WHERE scope_key = $1 AND actor_user_id = $2
                   AND audience = $3 AND conversation_id = $4
                   AND deleted_at_unix IS NULL
                "#,
                vec![
                    DataValue::String(scope_key.into()),
                    DataValue::String(actor_user_id.into()),
                    DataValue::String(audience.as_str().into()),
                    DataValue::String(conversation_id.into()),
                ],
            ))
            .await
            .map_err(map_err)?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        Ok(Some(AssistantThread {
            conversation_id: row_str(row, "conversation_id")?,
            actor_user_id: row_str(row, "actor_user_id")?,
            tenant: parse_tenant(row.get("tenant_id"), &row_str(row, "scope_key")?)?,
            scope_key: row_str(row, "scope_key")?,
            audience: parse_audience(&row_str(row, "audience")?)?,
            summary: row_str(row, "summary")?,
            active_run_id: row_opt_str(row, "active_run_id"),
            version: row_i64(row, "version")? as u64,
            deleted_at_unix: match row.get("deleted_at_unix") {
                Some(DataValue::I64(n)) => Some(*n as u64),
                _ => None,
            },
            updated_at_unix: row_i64(row, "updated_at_unix")? as u64,
        }))
    }
}

impl AssistantAgentStore for PgAssistantAgentStore {
    fn upsert_thread<'a>(
        &'a self,
        thread: AssistantThread,
    ) -> AssistantStoreFuture<'a, AssistantThread> {
        Box::pin(async move {
            self.db
                .execute(Statement::new(
                    r#"
                    INSERT INTO assistant_thread
                      (conversation_id, actor_user_id, tenant_id, scope_key, audience,
                       summary, active_run_id, version, updated_at)
                    VALUES ($1,$2,$3,$4,$5,$6,$7,$8,NOW())
                    ON CONFLICT (scope_key, actor_user_id, audience, conversation_id) DO UPDATE
                      SET tenant_id = EXCLUDED.tenant_id,
                          summary = EXCLUDED.summary,
                          active_run_id = EXCLUDED.active_run_id,
                          version = EXCLUDED.version,
                          updated_at = NOW()
                    "#,
                    vec![
                        DataValue::String(thread.conversation_id.clone()),
                        DataValue::String(thread.actor_user_id.clone()),
                        match tenant_id_str(&thread.tenant) {
                            Some(s) => DataValue::String(s),
                            None => DataValue::Null,
                        },
                        DataValue::String(thread.scope_key.clone()),
                        DataValue::String(thread.audience.as_str().into()),
                        DataValue::String(thread.summary.clone()),
                        match &thread.active_run_id {
                            Some(id) => DataValue::String(id.clone()),
                            None => DataValue::Null,
                        },
                        DataValue::I64(thread.version as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            Ok(thread)
        })
    }

    fn load_thread<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        audience: Audience,
        conversation_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<AssistantThread>> {
        Box::pin(async move {
            self.load_thread_row(actor_user_id, scope_key, audience, conversation_id)
                .await
        })
    }

    fn list_threads<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        audience: Audience,
        limit: usize,
        before_unix: Option<u64>,
    ) -> AssistantStoreFuture<'a, Vec<crate::AssistantThreadSummary>> {
        Box::pin(async move {
            let limit = if limit == 0 { 50 } else { limit.min(100) };
            let before = before_unix.unwrap_or(i64::MAX as u64) as i64;
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT t.conversation_id, t.summary,
                           EXTRACT(EPOCH FROM t.updated_at)::bigint AS updated_at_unix,
                           t.active_run_id,
                           COALESCE(m.message_count, 0) AS message_count,
                           r.status AS active_run_status
                      FROM assistant_thread t
                      LEFT JOIN LATERAL (
                        SELECT COUNT(*)::bigint AS message_count
                          FROM assistant_message msg
                         WHERE msg.scope_key = t.scope_key
                           AND msg.actor_user_id = t.actor_user_id
                           AND msg.conversation_id = t.conversation_id
                      ) m ON true
                      LEFT JOIN forge_agent_runs r
                        ON r.run_id = t.active_run_id
                     WHERE t.scope_key = $1
                       AND t.actor_user_id = $2
                       AND t.audience = $3
                       AND t.deleted_at_unix IS NULL
                       AND EXTRACT(EPOCH FROM t.updated_at)::bigint < $4
                     ORDER BY t.updated_at DESC, t.conversation_id DESC
                     LIMIT $5
                    "#,
                    vec![
                        DataValue::String(scope_key.into()),
                        DataValue::String(actor_user_id.into()),
                        DataValue::String(audience.as_str().into()),
                        DataValue::I64(before),
                        DataValue::I64(limit as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let active_run_status =
                    row_opt_str(&row, "active_run_status").and_then(|s| parse_run_status(&s));
                out.push(crate::AssistantThreadSummary {
                    conversation_id: row_str(&row, "conversation_id")?,
                    summary: row_str(&row, "summary")?,
                    updated_at_unix: row_i64(&row, "updated_at_unix")? as u64,
                    message_count: row_i64(&row, "message_count")? as u64,
                    active_run_id: row_opt_str(&row, "active_run_id"),
                    active_run_status,
                });
            }
            Ok(out)
        })
    }

    fn rename_thread<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        audience: Audience,
        conversation_id: &'a str,
        summary: &'a str,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let res = self
                .db
                .execute(Statement::new(
                    r#"
                    UPDATE assistant_thread
                       SET summary = $5,
                           version = version + 1,
                           updated_at = NOW()
                     WHERE scope_key = $1
                       AND actor_user_id = $2
                       AND audience = $3
                       AND conversation_id = $4
                       AND deleted_at_unix IS NULL
                    "#,
                    vec![
                        DataValue::String(scope_key.into()),
                        DataValue::String(actor_user_id.into()),
                        DataValue::String(audience.as_str().into()),
                        DataValue::String(conversation_id.into()),
                        DataValue::String(summary.into()),
                    ],
                ))
                .await
                .map_err(map_err)?;
            if res.rows_affected == 0 {
                return Err(AssistantStoreError::NotFound);
            }
            Ok(())
        })
    }

    fn delete_thread<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        audience: Audience,
        conversation_id: &'a str,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let _ = self
                .db
                .execute(Statement::new(
                    r#"
                    UPDATE assistant_thread
                       SET deleted_at_unix = EXTRACT(EPOCH FROM NOW())::bigint,
                           version = version + 1,
                           active_run_id = NULL,
                           updated_at = NOW()
                     WHERE scope_key = $1
                       AND actor_user_id = $2
                       AND audience = $3
                       AND conversation_id = $4
                       AND deleted_at_unix IS NULL
                    "#,
                    vec![
                        DataValue::String(scope_key.into()),
                        DataValue::String(actor_user_id.into()),
                        DataValue::String(audience.as_str().into()),
                        DataValue::String(conversation_id.into()),
                    ],
                ))
                .await
                .map_err(map_err)?;
            Ok(())
        })
    }

    fn upsert_feedback<'a>(
        &'a self,
        feedback: AssistantFeedback,
    ) -> AssistantStoreFuture<'a, AssistantFeedback> {
        Box::pin(async move {
            let owned = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT envelope
                      FROM forge_agent_runs
                     WHERE run_id = $1 AND scope_key = $2 AND actor_user_id = $3
                     LIMIT 1
                    "#,
                    vec![
                        DataValue::String(feedback.run_id.clone()),
                        DataValue::String(feedback.scope_key.clone()),
                        DataValue::String(feedback.actor_user_id.clone()),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let Some(row) = owned.first() else {
                return Err(AssistantStoreError::NotFound);
            };
            let state: AgentRunState =
                serde_json::from_value(row_json(row, "envelope")?).map_err(map_err)?;
            if state.conversation_id != feedback.conversation_id {
                return Err(AssistantStoreError::NotFound);
            }
            self.db
                .execute(Statement::new(
                    r#"
                    INSERT INTO assistant_feedback
                      (run_id, conversation_id, actor_user_id, scope_key, rating, comment, created_at)
                    VALUES ($1, $2, $3, $4, $5, $6, to_timestamp($7))
                    ON CONFLICT (run_id, actor_user_id) DO UPDATE
                      SET rating = EXCLUDED.rating,
                          comment = EXCLUDED.comment,
                          conversation_id = EXCLUDED.conversation_id,
                          scope_key = EXCLUDED.scope_key,
                          created_at = EXCLUDED.created_at
                    "#,
                    vec![
                        DataValue::String(feedback.run_id.clone()),
                        DataValue::String(feedback.conversation_id.clone()),
                        DataValue::String(feedback.actor_user_id.clone()),
                        DataValue::String(feedback.scope_key.clone()),
                        DataValue::I64(feedback.rating as i64),
                        match &feedback.comment {
                            Some(c) => DataValue::String(c.clone()),
                            None => DataValue::Null,
                        },
                        DataValue::I64(feedback.created_at_unix as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            Ok(feedback)
        })
    }

    fn get_feedback<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<AssistantFeedback>> {
        Box::pin(async move {
            let owned = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT 1
                      FROM forge_agent_runs
                     WHERE run_id = $1 AND scope_key = $2 AND actor_user_id = $3
                     LIMIT 1
                    "#,
                    vec![
                        DataValue::String(run_id.into()),
                        DataValue::String(scope_key.into()),
                        DataValue::String(actor_user_id.into()),
                    ],
                ))
                .await
                .map_err(map_err)?;
            if owned.is_empty() {
                return Err(AssistantStoreError::Forbidden);
            }
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT run_id, conversation_id, actor_user_id, scope_key, rating, comment,
                           EXTRACT(EPOCH FROM created_at)::bigint AS created_at_unix
                      FROM assistant_feedback
                     WHERE run_id = $1 AND actor_user_id = $2 AND scope_key = $3
                     LIMIT 1
                    "#,
                    vec![
                        DataValue::String(run_id.into()),
                        DataValue::String(actor_user_id.into()),
                        DataValue::String(scope_key.into()),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let Some(row) = rows.first() else {
                return Ok(None);
            };
            Ok(Some(AssistantFeedback {
                run_id: match row.get("run_id") {
                    Some(DataValue::String(v)) => v.clone(),
                    _ => run_id.to_string(),
                },
                conversation_id: match row.get("conversation_id") {
                    Some(DataValue::String(v)) => v.clone(),
                    _ => String::new(),
                },
                actor_user_id: actor_user_id.to_string(),
                scope_key: scope_key.to_string(),
                rating: match row.get("rating") {
                    Some(DataValue::I64(v)) => *v as i16,
                    _ => 0,
                },
                comment: match row.get("comment") {
                    Some(DataValue::String(v)) => Some(v.clone()),
                    _ => None,
                },
                created_at_unix: match row.get("created_at_unix") {
                    Some(DataValue::I64(v)) => *v as u64,
                    _ => 0,
                },
            }))
        })
    }

    fn list_feedback_eval_rows<'a>(
        &'a self,
        scope_key: &'a str,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantFeedbackEvalRow>> {
        Box::pin(async move {
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT f.run_id, f.conversation_id, f.rating, f.comment, r.envelope
                      FROM assistant_feedback f
                 LEFT JOIN forge_agent_runs r
                        ON r.run_id = f.run_id
                       AND r.scope_key = f.scope_key
                       AND r.actor_user_id = f.actor_user_id
                     WHERE f.scope_key = $1
                     ORDER BY f.created_at DESC
                     LIMIT $2
                    "#,
                    vec![
                        DataValue::String(scope_key.into()),
                        DataValue::I64(limit.max(1) as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let (input_summary, output_summary) = match row.get("envelope") {
                    Some(_) => {
                        let state: AgentRunState =
                            serde_json::from_value(row_json(&row, "envelope")?).map_err(map_err)?;
                        (
                            truncate_summary(&state.input),
                            truncate_summary(state.last_output.as_deref().unwrap_or("")),
                        )
                    }
                    None => (String::new(), String::new()),
                };
                out.push(AssistantFeedbackEvalRow {
                    run_id: match row.get("run_id") {
                        Some(DataValue::String(v)) => v.clone(),
                        _ => continue,
                    },
                    conversation_id: match row.get("conversation_id") {
                        Some(DataValue::String(v)) => v.clone(),
                        _ => String::new(),
                    },
                    rating: match row.get("rating") {
                        Some(DataValue::I64(v)) => *v as i16,
                        _ => 0,
                    },
                    comment: match row.get("comment") {
                        Some(DataValue::String(v)) => Some(v.clone()),
                        _ => None,
                    },
                    input_summary,
                    output_summary,
                });
            }
            Ok(out)
        })
    }

    fn load_messages<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        conversation_id: &'a str,
        after_seq: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantMessage>> {
        Box::pin(async move {
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT m.conversation_id, m.scope_key, m.actor_user_id, m.message_seq, m.role,
                           m.payload, m.run_id, EXTRACT(EPOCH FROM m.created_at)::bigint AS at_unix
                      FROM assistant_message m
                     WHERE m.scope_key = $1 AND m.actor_user_id = $2
                       AND m.conversation_id = $3 AND m.message_seq > $4
                       AND EXISTS (
                         SELECT 1 FROM assistant_thread t
                          WHERE t.scope_key = m.scope_key
                            AND t.actor_user_id = m.actor_user_id
                            AND t.conversation_id = m.conversation_id
                            AND t.deleted_at_unix IS NULL
                       )
                     ORDER BY m.message_seq ASC
                     LIMIT $5
                    "#,
                    vec![
                        DataValue::String(scope_key.into()),
                        DataValue::String(actor_user_id.into()),
                        DataValue::String(conversation_id.into()),
                        DataValue::I64(after_seq as i64),
                        DataValue::I64(limit as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                out.push(AssistantMessage {
                    conversation_id: row_str(&row, "conversation_id")?,
                    scope_key: row_str(&row, "scope_key")?,
                    actor_user_id: row_str(&row, "actor_user_id")?,
                    message_seq: row_i64(&row, "message_seq")? as u64,
                    role: parse_role(&row_str(&row, "role")?)?,
                    payload: row_json(&row, "payload")?,
                    run_id: row_opt_str(&row, "run_id"),
                    at_unix: row_i64(&row, "at_unix")? as u64,
                });
            }
            Ok(out)
        })
    }

    fn load_recent_messages<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        conversation_id: &'a str,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantMessage>> {
        Box::pin(async move {
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT m.conversation_id, m.scope_key, m.actor_user_id, m.message_seq, m.role,
                           m.payload, m.run_id, EXTRACT(EPOCH FROM m.created_at)::bigint AS at_unix
                      FROM assistant_message m
                     WHERE m.scope_key = $1 AND m.actor_user_id = $2
                       AND m.conversation_id = $3
                       AND EXISTS (
                         SELECT 1 FROM assistant_thread t
                          WHERE t.scope_key = m.scope_key
                            AND t.actor_user_id = m.actor_user_id
                            AND t.conversation_id = m.conversation_id
                            AND t.deleted_at_unix IS NULL
                       )
                     ORDER BY m.message_seq DESC
                     LIMIT $4
                    "#,
                    vec![
                        DataValue::String(scope_key.into()),
                        DataValue::String(actor_user_id.into()),
                        DataValue::String(conversation_id.into()),
                        DataValue::I64(limit as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                out.push(AssistantMessage {
                    conversation_id: row_str(&row, "conversation_id")?,
                    scope_key: row_str(&row, "scope_key")?,
                    actor_user_id: row_str(&row, "actor_user_id")?,
                    message_seq: row_i64(&row, "message_seq")? as u64,
                    role: parse_role(&row_str(&row, "role")?)?,
                    payload: row_json(&row, "payload")?,
                    run_id: row_opt_str(&row, "run_id"),
                    at_unix: row_i64(&row, "at_unix")? as u64,
                });
            }
            out.reverse();
            Ok(out)
        })
    }

    fn append_message<'a>(
        &'a self,
        message: AssistantMessage,
        expected_seq: u64,
    ) -> AssistantStoreFuture<'a, AssistantMessage> {
        Box::pin(async move {
            if message.message_seq != expected_seq {
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_seq,
                    actual: message.message_seq,
                });
            }
            let max_rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT COALESCE(MAX(message_seq), 0)::bigint AS m
                      FROM assistant_message
                     WHERE scope_key = $1 AND actor_user_id = $2 AND conversation_id = $3
                    "#,
                    vec![
                        DataValue::String(message.scope_key.clone()),
                        DataValue::String(message.actor_user_id.clone()),
                        DataValue::String(message.conversation_id.clone()),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let next = max_rows
                .first()
                .map(|r| row_i64(r, "m"))
                .transpose()?
                .unwrap_or(0)
                .saturating_add(1) as u64;
            if expected_seq != next {
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_seq,
                    actual: next,
                });
            }
            let res = self
                .db
                .execute(Statement::new(
                    r#"
                    INSERT INTO assistant_message
                      (conversation_id, scope_key, actor_user_id, message_seq, role, payload, run_id)
                    VALUES ($1,$2,$3,$4,$5,$6,$7)
                    ON CONFLICT DO NOTHING
                    "#,
                    vec![
                        DataValue::String(message.conversation_id.clone()),
                        DataValue::String(message.scope_key.clone()),
                        DataValue::String(message.actor_user_id.clone()),
                        DataValue::I64(message.message_seq as i64),
                        DataValue::String(role_str(message.role).into()),
                        DataValue::Json(message.payload.clone()),
                        match &message.run_id {
                            Some(id) => DataValue::String(id.clone()),
                            None => DataValue::Null,
                        },
                    ],
                ))
                .await
                .map_err(map_err)?;
            if res.rows_affected == 0 {
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_seq,
                    actual: expected_seq,
                });
            }
            Ok(message)
        })
    }

    fn claim_active_run<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        run_id: &'a str,
        expected_version: u64,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    UPDATE assistant_thread
                       SET active_run_id = $1,
                           version = version + 1,
                           updated_at = NOW()
                     WHERE scope_key = $2 AND actor_user_id = $3
                       AND audience = $4 AND conversation_id = $5
                       AND version = $6
                       AND (active_run_id IS NULL OR active_run_id = $1)
                 RETURNING version, active_run_id
                    "#,
                    vec![
                        DataValue::String(run_id.into()),
                        DataValue::String(thread.scope_key.clone()),
                        DataValue::String(thread.actor_user_id.clone()),
                        DataValue::String(thread.audience.as_str().into()),
                        DataValue::String(thread.conversation_id.clone()),
                        DataValue::I64(expected_version as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let Some(row) = rows.first() else {
                let current = self
                    .load_thread_row(
                        &thread.actor_user_id,
                        &thread.scope_key,
                        thread.audience,
                        &thread.conversation_id,
                    )
                    .await?;
                let actual = current.map(|t| t.version).unwrap_or(0);
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_version,
                    actual,
                });
            };
            thread.active_run_id = row_opt_str(row, "active_run_id");
            thread.version = row_i64(row, "version")? as u64;
            Ok(())
        })
    }

    fn create_run<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        expected_thread_version: u64,
        state: &'a AgentRunState,
        event: AssistantRunEvent,
    ) -> AssistantStoreFuture<'a, u64> {
        Box::pin(async move {
            if event.seq != 1
                || event.run_id != state.run_id
                || event.conversation_id != thread.conversation_id
                || event.scope_key != thread.scope_key
                || event.actor_user_id != thread.actor_user_id
                || event.tenant != thread.tenant
            {
                return Err(AssistantStoreError::Storage(
                    "initial event does not match run/thread scope".into(),
                ));
            }
            let mut tx = self.db.begin().await.map_err(map_err)?;
            tx.execute(Statement::new(
                r#"
                INSERT INTO assistant_thread
                  (conversation_id, actor_user_id, tenant_id, scope_key, audience,
                   summary, active_run_id, version, updated_at)
                VALUES ($1,$2,$3,$4,$5,$6,NULL,1,NOW())
                ON CONFLICT (scope_key, actor_user_id, audience, conversation_id) DO NOTHING
                "#,
                vec![
                    DataValue::String(thread.conversation_id.clone()),
                    DataValue::String(thread.actor_user_id.clone()),
                    match tenant_id_str(&thread.tenant) {
                        Some(id) => DataValue::String(id),
                        None => DataValue::Null,
                    },
                    DataValue::String(thread.scope_key.clone()),
                    DataValue::String(thread.audience.as_str().into()),
                    DataValue::String(thread.summary.clone()),
                ],
            ))
            .await
            .map_err(map_err)?;
            let rows = tx
                .fetch_all(Statement::new(
                    r#"
                    UPDATE assistant_thread
                       SET active_run_id = $1,
                           version = version + 1,
                           updated_at = NOW()
                     WHERE scope_key = $2 AND actor_user_id = $3
                       AND audience = $4 AND conversation_id = $5
                       AND version = $6
                       AND active_run_id IS NULL
                 RETURNING version, active_run_id
                    "#,
                    vec![
                        DataValue::String(state.run_id.clone()),
                        DataValue::String(thread.scope_key.clone()),
                        DataValue::String(thread.actor_user_id.clone()),
                        DataValue::String(thread.audience.as_str().into()),
                        DataValue::String(thread.conversation_id.clone()),
                        DataValue::I64(expected_thread_version as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let Some(row) = rows.first() else {
                let current = tx
                    .fetch_all(Statement::new(
                        r#"
                        SELECT version FROM assistant_thread
                         WHERE scope_key = $1 AND actor_user_id = $2
                           AND audience = $3 AND conversation_id = $4
                        "#,
                        vec![
                            DataValue::String(thread.scope_key.clone()),
                            DataValue::String(thread.actor_user_id.clone()),
                            DataValue::String(thread.audience.as_str().into()),
                            DataValue::String(thread.conversation_id.clone()),
                        ],
                    ))
                    .await
                    .map_err(map_err)?;
                let actual = current
                    .first()
                    .map(|row| row_i64(row, "version"))
                    .transpose()?
                    .unwrap_or(0) as u64;
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_thread_version,
                    actual,
                });
            };

            let mut stored = state.clone();
            stored.store_version = 1;
            let envelope = serde_json::to_value(&stored).map_err(map_err)?;
            let status = format!("{:?}", stored.status).to_ascii_lowercase();
            tx.execute(Statement::new(
                r#"
                INSERT INTO forge_agent_runs
                  (run_id, conversation_id, version, status, envelope,
                   tenant_id, scope_key, actor_user_id, updated_at)
                VALUES ($1,$2,1,$3,$4,$5,$6,$7,NOW())
                "#,
                vec![
                    DataValue::String(stored.run_id.clone()),
                    DataValue::String(stored.conversation_id.clone()),
                    DataValue::String(status),
                    DataValue::Json(envelope),
                    match tenant_id_str(&thread.tenant) {
                        Some(id) => DataValue::String(id),
                        None => DataValue::Null,
                    },
                    DataValue::String(thread.scope_key.clone()),
                    DataValue::String(thread.actor_user_id.clone()),
                ],
            ))
            .await
            .map_err(map_err)?;
            tx.execute(Statement::new(
                r#"
                INSERT INTO assistant_run_control
                  (run_id, tenant_id, scope_key, actor_user_id, cancel_requested)
                VALUES ($1,$2,$3,$4,FALSE)
                "#,
                vec![
                    DataValue::String(stored.run_id.clone()),
                    match tenant_id_str(&thread.tenant) {
                        Some(id) => DataValue::String(id),
                        None => DataValue::Null,
                    },
                    DataValue::String(thread.scope_key.clone()),
                    DataValue::String(thread.actor_user_id.clone()),
                ],
            ))
            .await
            .map_err(map_err)?;
            let payload = serde_json::to_value(&event.kind).map_err(map_err)?;
            let kind_tag = payload
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("event")
                .to_string();
            tx.execute(Statement::new(
                r#"
                INSERT INTO assistant_run_event
                  (run_id, tenant_id, scope_key, actor_user_id, conversation_id,
                   seq, kind, payload)
                VALUES ($1,$2,$3,$4,$5,1,$6,$7)
                "#,
                vec![
                    DataValue::String(event.run_id.clone()),
                    match tenant_id_str(&thread.tenant) {
                        Some(id) => DataValue::String(id),
                        None => DataValue::Null,
                    },
                    DataValue::String(event.scope_key.clone()),
                    DataValue::String(event.actor_user_id.clone()),
                    DataValue::String(event.conversation_id.clone()),
                    DataValue::String(kind_tag),
                    DataValue::Json(payload),
                ],
            ))
            .await
            .map_err(map_err)?;
            tx.execute(Statement::new(
                r#"
                INSERT INTO assistant_run_seq (run_id, next_seq)
                VALUES ($1, 2)
                ON CONFLICT (run_id) DO NOTHING
                "#,
                vec![DataValue::String(event.run_id.clone())],
            ))
            .await
            .map_err(map_err)?;
            tx.commit().await.map_err(map_err)?;
            thread.active_run_id = row_opt_str(row, "active_run_id");
            thread.version = row_i64(row, "version")? as u64;
            Ok(1)
        })
    }

    fn save_event<'a>(
        &'a self,
        event: AssistantRunEvent,
        expected_seq: u64,
    ) -> AssistantStoreFuture<'a, AssistantRunEvent> {
        Box::pin(async move {
            let saved = self.append_event(event).await?;
            if saved.seq != expected_seq {
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_seq,
                    actual: saved.seq,
                });
            }
            Ok(saved)
        })
    }

    fn append_event<'a>(
        &'a self,
        mut event: AssistantRunEvent,
    ) -> AssistantStoreFuture<'a, AssistantRunEvent> {
        Box::pin(async move {
            let payload = serde_json::to_value(&event.kind)
                .map_err(|e| AssistantStoreError::Storage(e.to_string()))?;
            let kind_tag = payload
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("event")
                .to_string();
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    WITH bumped AS (
                      INSERT INTO assistant_run_seq (run_id, next_seq) VALUES ($1, 2)
                      ON CONFLICT (run_id) DO UPDATE
                        SET next_seq = assistant_run_seq.next_seq + 1
                      RETURNING next_seq - 1 AS seq
                    )
                    INSERT INTO assistant_run_event
                      (run_id, tenant_id, scope_key, actor_user_id, conversation_id,
                       seq, kind, payload)
                    SELECT $1,$2,$3,$4,$5,bumped.seq,$6,$7 FROM bumped
                    RETURNING seq
                    "#,
                    vec![
                        DataValue::String(event.run_id.clone()),
                        match tenant_id_str(&event.tenant) {
                            Some(s) => DataValue::String(s),
                            None => DataValue::Null,
                        },
                        DataValue::String(event.scope_key.clone()),
                        DataValue::String(event.actor_user_id.clone()),
                        DataValue::String(event.conversation_id.clone()),
                        DataValue::String(kind_tag),
                        DataValue::Json(payload),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let seq = rows
                .first()
                .map(|r| row_i64(r, "seq"))
                .transpose()?
                .ok_or_else(|| AssistantStoreError::Storage("append_event returned no seq".into()))?
                as u64;
            event.seq = seq;
            Ok(event)
        })
    }

    fn events_after<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
        after_seq: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantRunEvent>> {
        Box::pin(async move {
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT run_id, tenant_id, scope_key, actor_user_id, conversation_id,
                           seq, payload,
                           EXTRACT(EPOCH FROM created_at)::bigint AS at_unix
                      FROM assistant_run_event
                     WHERE run_id = $1 AND scope_key = $2 AND actor_user_id = $3
                       AND seq > $4
                     ORDER BY seq ASC
                     LIMIT $5
                    "#,
                    vec![
                        DataValue::String(run_id.into()),
                        DataValue::String(scope_key.into()),
                        DataValue::String(actor_user_id.into()),
                        DataValue::I64(after_seq as i64),
                        DataValue::I64(limit as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let payload = row_json(&row, "payload")?;
                let kind = serde_json::from_value(payload).map_err(map_err)?;
                let scope = row_str(&row, "scope_key")?;
                out.push(AssistantRunEvent {
                    run_id: row_str(&row, "run_id")?,
                    tenant: parse_tenant(row.get("tenant_id"), &scope)?,
                    scope_key: scope,
                    actor_user_id: row_str(&row, "actor_user_id")?,
                    conversation_id: row_str(&row, "conversation_id")?,
                    seq: row_i64(&row, "seq")? as u64,
                    kind,
                    at_unix: row_i64(&row, "at_unix")? as u64,
                });
            }
            Ok(out)
        })
    }

    fn finish_turn<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        state: &'a AgentRunState,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let _ = self
                .commit_terminal(thread, state, AssistantRunEventKind::RunFinished)
                .await?;
            Ok(())
        })
    }

    fn commit_terminal<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        state: &'a AgentRunState,
        kind: AssistantRunEventKind,
    ) -> AssistantStoreFuture<'a, bool> {
        Box::pin(async move {
            let mut tx = self.db.begin().await.map_err(map_err)?;
            let rows = tx
                .fetch_all(Statement::new(
                    r#"
                    SELECT version, active_run_id, summary
                      FROM assistant_thread
                     WHERE scope_key=$1 AND actor_user_id=$2 AND audience=$3
                       AND conversation_id=$4
                     FOR UPDATE
                    "#,
                    vec![
                        DataValue::String(thread.scope_key.clone()),
                        DataValue::String(thread.actor_user_id.clone()),
                        DataValue::String(thread.audience.as_str().into()),
                        DataValue::String(thread.conversation_id.clone()),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let Some(row) = rows.first() else {
                return Err(AssistantStoreError::NotFound);
            };
            let active = row_opt_str(row, "active_run_id");
            let terminal_rows = tx
                .fetch_all(Statement::new(
                    r#"
                    SELECT 1 FROM assistant_run_event
                     WHERE run_id = $1
                       AND kind IN ('run_finished','run_cancelled','run_failed')
                     LIMIT 1
                    "#,
                    vec![DataValue::String(state.run_id.clone())],
                ))
                .await
                .map_err(map_err)?;
            let already_terminal = !terminal_rows.is_empty();
            if active.as_deref() != Some(state.run_id.as_str()) && already_terminal {
                thread.version = row_i64(row, "version")? as u64;
                thread.active_run_id = active;
                thread.summary = row_str(row, "summary").unwrap_or_default();
                tx.commit().await.map_err(map_err)?;
                return Ok(false);
            }

            let max_rows = tx
                .fetch_all(Statement::new(
                    r#"
                    SELECT COALESCE(MAX(message_seq), 0)::bigint AS m
                      FROM assistant_message
                     WHERE scope_key = $1 AND actor_user_id = $2 AND conversation_id = $3
                    "#,
                    vec![
                        DataValue::String(thread.scope_key.clone()),
                        DataValue::String(thread.actor_user_id.clone()),
                        DataValue::String(thread.conversation_id.clone()),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let mut seq = max_rows
                .first()
                .map(|r| row_i64(r, "m"))
                .transpose()?
                .unwrap_or(0) as u64;
            let new_messages = state.messages.get(state.history_len..).unwrap_or(&[]);
            for msg in new_messages {
                seq += 1;
                let payload = serde_json::to_value(msg).map_err(map_err)?;
                tx.execute(Statement::new(
                    r#"
                    INSERT INTO assistant_message
                      (conversation_id, scope_key, actor_user_id, message_seq, role, payload, run_id)
                    VALUES ($1,$2,$3,$4,$5,$6,$7)
                    ON CONFLICT DO NOTHING
                    "#,
                    vec![
                        DataValue::String(thread.conversation_id.clone()),
                        DataValue::String(thread.scope_key.clone()),
                        DataValue::String(thread.actor_user_id.clone()),
                        DataValue::I64(seq as i64),
                        DataValue::String(role_str(msg.role).into()),
                        DataValue::Json(payload),
                        DataValue::String(state.run_id.clone()),
                    ],
                ))
                .await
                .map_err(map_err)?;
            }
            let summary = format!("run {} finished", state.run_id);
            let updated = tx
                .fetch_all(Statement::new(
                    r#"
                    UPDATE assistant_thread
                       SET active_run_id = NULL,
                           version = version + 1,
                           summary = $1,
                           updated_at = NOW()
                     WHERE scope_key = $2 AND actor_user_id = $3
                       AND audience = $4 AND conversation_id = $5
                 RETURNING version
                    "#,
                    vec![
                        DataValue::String(summary.clone()),
                        DataValue::String(thread.scope_key.clone()),
                        DataValue::String(thread.actor_user_id.clone()),
                        DataValue::String(thread.audience.as_str().into()),
                        DataValue::String(thread.conversation_id.clone()),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let Some(urow) = updated.first() else {
                return Err(AssistantStoreError::NotFound);
            };
            thread.active_run_id = None;
            thread.version = row_i64(urow, "version")? as u64;
            thread.summary = summary;

            if already_terminal {
                tx.commit().await.map_err(map_err)?;
                return Ok(false);
            }

            let payload = serde_json::to_value(&kind).map_err(map_err)?;
            let kind_tag = payload
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("event")
                .to_string();
            let allocated = tx
                .fetch_all(Statement::new(
                    r#"
                    WITH bumped AS (
                      INSERT INTO assistant_run_seq (run_id, next_seq) VALUES ($1, 2)
                      ON CONFLICT (run_id) DO UPDATE
                        SET next_seq = assistant_run_seq.next_seq + 1
                      RETURNING next_seq - 1 AS seq
                    )
                    INSERT INTO assistant_run_event
                      (run_id, tenant_id, scope_key, actor_user_id, conversation_id,
                       seq, kind, payload)
                    SELECT $1,$2,$3,$4,$5,bumped.seq,$6,$7 FROM bumped
                    RETURNING seq
                    "#,
                    vec![
                        DataValue::String(state.run_id.clone()),
                        match tenant_id_str(&thread.tenant) {
                            Some(s) => DataValue::String(s),
                            None => DataValue::Null,
                        },
                        DataValue::String(thread.scope_key.clone()),
                        DataValue::String(thread.actor_user_id.clone()),
                        DataValue::String(thread.conversation_id.clone()),
                        DataValue::String(kind_tag),
                        DataValue::Json(payload),
                    ],
                ))
                .await
                .map_err(map_err)?;
            if allocated.is_empty() {
                return Err(AssistantStoreError::Storage(
                    "commit_terminal allocated no seq".into(),
                ));
            }
            tx.commit().await.map_err(map_err)?;
            Ok(true)
        })
    }

    fn request_cancel<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let existing = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT scope_key, actor_user_id FROM assistant_run_control WHERE run_id = $1
                    "#,
                    vec![DataValue::String(run_id.into())],
                ))
                .await
                .map_err(map_err)?;
            if let Some(row) = existing.first() {
                if row_str(row, "scope_key")? != scope_key
                    || row_str(row, "actor_user_id")? != actor_user_id
                {
                    return Err(AssistantStoreError::Forbidden);
                }
            }
            self.db
                .execute(Statement::new(
                    r#"
                    INSERT INTO assistant_run_control
                      (run_id, tenant_id, scope_key, actor_user_id, cancel_requested, requested_at)
                    VALUES ($1, NULL, $2, $3, TRUE, NOW())
                    ON CONFLICT (run_id) DO UPDATE
                      SET cancel_requested = TRUE, requested_at = NOW()
                    "#,
                    vec![
                        DataValue::String(run_id.into()),
                        DataValue::String(scope_key.into()),
                        DataValue::String(actor_user_id.into()),
                    ],
                ))
                .await
                .map_err(map_err)?;
            pg_notify_run_wake(&self.db, run_id).await?;
            Ok(())
        })
    }

    fn is_cancel_requested<'a>(&'a self, run_id: &'a str) -> AssistantStoreFuture<'a, bool> {
        Box::pin(async move {
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT cancel_requested FROM assistant_run_control WHERE run_id = $1
                    "#,
                    vec![DataValue::String(run_id.into())],
                ))
                .await
                .map_err(map_err)?;
            rows.first()
                .map(|r| row_bool(r, "cancel_requested"))
                .transpose()
                .map(|v| v.unwrap_or(false))
        })
    }

    fn wait_cancel_requested<'a>(&'a self, run_id: &'a str) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            loop {
                let rows = self
                    .db
                    .fetch_all(Statement::new(
                        r#"
                        SELECT cancel_requested FROM assistant_run_control WHERE run_id = $1
                        "#,
                        vec![DataValue::String(run_id.into())],
                    ))
                    .await
                    .map_err(map_err)?;
                if rows
                    .first()
                    .map(|r| row_bool(r, "cancel_requested"))
                    .transpose()?
                    .unwrap_or(false)
                {
                    return Ok(());
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
    }

    fn acquire_lease<'a>(
        &'a self,
        scope_key: &'a str,
        run_id: &'a str,
        owner_id: &'a str,
        ttl_secs: u64,
    ) -> AssistantStoreFuture<'a, RunLease> {
        Box::pin(async move {
            let now = now_unix();
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT owner_id, fencing_token,
                           EXTRACT(EPOCH FROM expires_at)::bigint AS expires_at_unix
                      FROM assistant_run_lease WHERE run_id = $1
                    "#,
                    vec![DataValue::String(run_id.into())],
                ))
                .await
                .map_err(map_err)?;
            if let Some(row) = rows.first() {
                let expires = row_i64(row, "expires_at_unix")? as u64;
                let current_owner = row_str(row, "owner_id")?;
                if expires > now && current_owner != owner_id {
                    let token = row_i64(row, "fencing_token")? as u64;
                    return Err(AssistantStoreError::VersionConflict {
                        expected: token,
                        actual: token,
                    });
                }
            }
            let next_token = rows
                .first()
                .map(|r| row_i64(r, "fencing_token"))
                .transpose()?
                .unwrap_or(0)
                .saturating_add(1) as u64;
            let expires = now.saturating_add(ttl_secs);
            self.db
                .execute(Statement::new(
                    r#"
                    INSERT INTO assistant_run_lease
                      (run_id, scope_key, owner_id, fencing_token, heartbeat_at, expires_at)
                    VALUES (
                      $1, $2, $3, $4,
                      to_timestamp($5), to_timestamp($6)
                    )
                    ON CONFLICT (run_id) DO UPDATE
                      SET scope_key = EXCLUDED.scope_key,
                          owner_id = EXCLUDED.owner_id,
                          fencing_token = EXCLUDED.fencing_token,
                          heartbeat_at = EXCLUDED.heartbeat_at,
                          expires_at = EXCLUDED.expires_at
                    "#,
                    vec![
                        DataValue::String(run_id.into()),
                        DataValue::String(scope_key.into()),
                        DataValue::String(owner_id.into()),
                        DataValue::I64(next_token as i64),
                        DataValue::I64(now as i64),
                        DataValue::I64(expires as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            Ok(RunLease {
                run_id: run_id.to_string(),
                owner_id: owner_id.to_string(),
                fencing_token: next_token,
                acquired_at_unix: now,
                heartbeat_at_unix: now,
                expires_at_unix: expires,
            })
        })
    }

    fn renew_lease<'a>(
        &'a self,
        lease: &'a RunLease,
        ttl_secs: u64,
    ) -> AssistantStoreFuture<'a, RunLease> {
        Box::pin(async move {
            let now = now_unix();
            let expires = now.saturating_add(ttl_secs);
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    UPDATE assistant_run_lease
                       SET heartbeat_at = to_timestamp($1),
                           expires_at = to_timestamp($2)
                     WHERE run_id = $3 AND owner_id = $4 AND fencing_token = $5
                 RETURNING run_id
                    "#,
                    vec![
                        DataValue::I64(now as i64),
                        DataValue::I64(expires as i64),
                        DataValue::String(lease.run_id.clone()),
                        DataValue::String(lease.owner_id.clone()),
                        DataValue::I64(lease.fencing_token as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            if rows.is_empty() {
                return Err(AssistantStoreError::Forbidden);
            }
            Ok(RunLease {
                run_id: lease.run_id.clone(),
                owner_id: lease.owner_id.clone(),
                fencing_token: lease.fencing_token,
                acquired_at_unix: lease.acquired_at_unix,
                heartbeat_at_unix: now,
                expires_at_unix: expires,
            })
        })
    }

    fn release_lease<'a>(&'a self, lease: &'a RunLease) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    DELETE FROM assistant_run_lease
                     WHERE run_id = $1 AND owner_id = $2 AND fencing_token = $3
                 RETURNING run_id
                    "#,
                    vec![
                        DataValue::String(lease.run_id.clone()),
                        DataValue::String(lease.owner_id.clone()),
                        DataValue::I64(lease.fencing_token as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            if rows.is_empty() {
                let exists = self
                    .db
                    .fetch_all(Statement::new(
                        "SELECT 1 AS n FROM assistant_run_lease WHERE run_id = $1",
                        vec![DataValue::String(lease.run_id.clone())],
                    ))
                    .await
                    .map_err(map_err)?;
                if exists.is_empty() {
                    return Ok(());
                }
                return Err(AssistantStoreError::Forbidden);
            }
            Ok(())
        })
    }

    fn validate_fencing<'a>(&'a self, lease: &'a RunLease) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let now = now_unix();
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT owner_id, fencing_token,
                           EXTRACT(EPOCH FROM expires_at)::bigint AS expires_at_unix
                      FROM assistant_run_lease WHERE run_id = $1
                    "#,
                    vec![DataValue::String(lease.run_id.clone())],
                ))
                .await
                .map_err(map_err)?;
            let Some(row) = rows.first() else {
                return Err(AssistantStoreError::Forbidden);
            };
            if row_str(row, "owner_id")? != lease.owner_id
                || row_i64(row, "fencing_token")? as u64 != lease.fencing_token
                || (row_i64(row, "expires_at_unix")? as u64) <= now
            {
                return Err(AssistantStoreError::Forbidden);
            }
            Ok(())
        })
    }

    fn enqueue_effects<'a>(&'a self, effects: Vec<PendingEffect>) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            for effect in effects {
                let payload = serde_json::to_value(&effect).map_err(map_err)?;
                let kind = match &effect.effect {
                    forge_contracts::agent::AgentEffect::CallModel(_) => "call_model",
                    forge_contracts::agent::AgentEffect::ExecuteTool { .. } => "execute_tool",
                };
                let res = self
                    .db
                    .execute(Statement::new(
                        r#"
                        INSERT INTO assistant_effect_outbox
                          (effect_id, run_id, scope_key, transition_version, sequence,
                           kind, payload, status, attempts)
                        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
                        ON CONFLICT DO NOTHING
                        "#,
                        vec![
                            DataValue::String(effect.effect_id.clone()),
                            DataValue::String(effect.run_id.clone()),
                            DataValue::String(effect.scope_key.clone()),
                            DataValue::I64(effect.transition_version as i64),
                            DataValue::I64(effect.sequence as i64),
                            DataValue::String(kind.into()),
                            DataValue::Json(payload),
                            DataValue::String(effect_status_str(effect.status).into()),
                            DataValue::I64(effect.attempts as i64),
                        ],
                    ))
                    .await
                    .map_err(map_err)?;
                if res.rows_affected == 0 {
                    return Err(AssistantStoreError::VersionConflict {
                        expected: effect.sequence,
                        actual: effect.sequence,
                    });
                }
            }
            Ok(())
        })
    }

    fn claim_next_effect<'a>(
        &'a self,
        lease: &'a RunLease,
    ) -> AssistantStoreFuture<'a, Option<PendingEffect>> {
        Box::pin(async move {
            self.validate_fencing(lease).await?;
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    UPDATE assistant_effect_outbox
                       SET status = 'in_flight',
                           attempts = attempts + 1,
                           claimed_at = NOW()
                     WHERE effect_id = (
                       SELECT effect_id FROM assistant_effect_outbox
                        WHERE run_id = $1 AND status = 'pending'
                        ORDER BY transition_version ASC, sequence ASC
                        LIMIT 1
                        FOR UPDATE SKIP LOCKED
                     )
                 RETURNING payload
                    "#,
                    vec![DataValue::String(lease.run_id.clone())],
                ))
                .await
                .map_err(map_err)?;
            let Some(row) = rows.first() else {
                return Ok(None);
            };
            let mut effect: PendingEffect =
                serde_json::from_value(row_json(row, "payload")?).map_err(map_err)?;
            effect.status = EffectStatus::InFlight;
            effect.attempts = effect.attempts.saturating_add(1);
            Ok(Some(effect))
        })
    }

    fn finish_effect<'a>(
        &'a self,
        lease: &'a RunLease,
        effect_id: &'a str,
        status: EffectStatus,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            self.validate_fencing(lease).await?;
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    UPDATE assistant_effect_outbox
                       SET status = $1, finished_at = NOW()
                     WHERE effect_id = $2 AND run_id = $3
                 RETURNING effect_id
                    "#,
                    vec![
                        DataValue::String(effect_status_str(status).into()),
                        DataValue::String(effect_id.into()),
                        DataValue::String(lease.run_id.clone()),
                    ],
                ))
                .await
                .map_err(map_err)?;
            if rows.is_empty() {
                return Err(AssistantStoreError::NotFound);
            }
            Ok(())
        })
    }

    fn commit_transition_state<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        tenant: &'a TenantScope,
        state: &'a AgentRunState,
        expected_version: u64,
        events: Vec<crate::agent_store::AssistantRunEventKind>,
        effects: Vec<PendingEffect>,
    ) -> AssistantStoreFuture<'a, u64> {
        Box::pin(async move {
            let mut tx = self.db.begin().await.map_err(map_err)?;
            let rows = tx
                .fetch_all(Statement::new(
                    r#"
                    SELECT version, scope_key, actor_user_id
                      FROM forge_agent_runs WHERE run_id = $1 FOR UPDATE
                    "#,
                    vec![DataValue::String(state.run_id.clone())],
                ))
                .await
                .map_err(map_err)?;
            let Some(row) = rows.first() else {
                return Err(AssistantStoreError::NotFound);
            };
            if row_str(row, "scope_key")? != scope_key
                || row_str(row, "actor_user_id")? != actor_user_id
            {
                return Err(AssistantStoreError::Forbidden);
            }
            let current = row_i64(row, "version")? as u64;
            if current != expected_version {
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_version,
                    actual: current,
                });
            }
            let next = current.saturating_add(1);
            let mut stored = state.clone();
            stored.store_version = next;
            let envelope = serde_json::to_value(&stored).map_err(map_err)?;
            let status = format!("{:?}", stored.status).to_ascii_lowercase();
            tx.execute(Statement::new(
                r#"
                UPDATE forge_agent_runs
                   SET conversation_id = $2,
                       version = $3,
                       status = $4,
                       envelope = $5,
                       tenant_id = $6,
                       scope_key = $7,
                       actor_user_id = $8,
                       updated_at = NOW()
                 WHERE run_id = $1
                "#,
                vec![
                    DataValue::String(stored.run_id.clone()),
                    DataValue::String(stored.conversation_id.clone()),
                    DataValue::I64(next as i64),
                    DataValue::String(status),
                    DataValue::Json(envelope),
                    match tenant_id_str(tenant) {
                        Some(s) => DataValue::String(s),
                        None => DataValue::Null,
                    },
                    DataValue::String(scope_key.into()),
                    DataValue::String(actor_user_id.into()),
                ],
            ))
            .await
            .map_err(map_err)?;

            for kind in events {
                let payload = serde_json::to_value(&kind).map_err(map_err)?;
                let kind_tag = payload
                    .get("kind")
                    .and_then(|v| v.as_str())
                    .unwrap_or("event")
                    .to_string();
                let rows = tx
                    .fetch_all(Statement::new(
                        r#"
                        WITH bumped AS (
                          INSERT INTO assistant_run_seq (run_id, next_seq) VALUES ($1, 2)
                          ON CONFLICT (run_id) DO UPDATE
                            SET next_seq = assistant_run_seq.next_seq + 1
                          RETURNING next_seq - 1 AS seq
                        )
                        INSERT INTO assistant_run_event
                          (run_id, tenant_id, scope_key, actor_user_id, conversation_id,
                           seq, kind, payload)
                        SELECT $1,$2,$3,$4,$5,bumped.seq,$6,$7 FROM bumped
                        RETURNING seq
                        "#,
                        vec![
                            DataValue::String(stored.run_id.clone()),
                            match tenant_id_str(tenant) {
                                Some(s) => DataValue::String(s),
                                None => DataValue::Null,
                            },
                            DataValue::String(scope_key.into()),
                            DataValue::String(actor_user_id.into()),
                            DataValue::String(stored.conversation_id.clone()),
                            DataValue::String(kind_tag),
                            DataValue::Json(payload),
                        ],
                    ))
                    .await
                    .map_err(map_err)?;
                if rows.is_empty() {
                    return Err(AssistantStoreError::Storage(
                        "commit_transition_state allocated no seq".into(),
                    ));
                }
            }
            for effect in effects {
                let payload = serde_json::to_value(&effect).map_err(map_err)?;
                let kind = match &effect.effect {
                    forge_contracts::agent::AgentEffect::CallModel(_) => "call_model",
                    forge_contracts::agent::AgentEffect::ExecuteTool { .. } => "execute_tool",
                };
                let res = tx
                    .execute(Statement::new(
                        r#"
                        INSERT INTO assistant_effect_outbox
                          (effect_id, run_id, scope_key, transition_version, sequence,
                           kind, payload, status, attempts)
                        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
                        ON CONFLICT DO NOTHING
                        "#,
                        vec![
                            DataValue::String(effect.effect_id.clone()),
                            DataValue::String(effect.run_id.clone()),
                            DataValue::String(effect.scope_key.clone()),
                            DataValue::I64(effect.transition_version as i64),
                            DataValue::I64(effect.sequence as i64),
                            DataValue::String(kind.into()),
                            DataValue::Json(payload),
                            DataValue::String(effect_status_str(effect.status).into()),
                            DataValue::I64(effect.attempts as i64),
                        ],
                    ))
                    .await
                    .map_err(map_err)?;
                if res.rows_affected == 0 {
                    return Err(AssistantStoreError::VersionConflict {
                        expected: effect.sequence,
                        actual: effect.sequence,
                    });
                }
            }
            tx.commit().await.map_err(map_err)?;
            Ok(next)
        })
    }

    fn save_run_state<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        tenant: &'a TenantScope,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
    ) -> AssistantStoreFuture<'a, u64> {
        Box::pin(async move {
            let mut stored = state.clone();
            stored.store_version = expected_version
                .map(|version| version.saturating_add(1))
                .unwrap_or(1);
            let envelope = serde_json::to_value(&stored).map_err(map_err)?;
            let status = format!("{:?}", state.status).to_ascii_lowercase();
            let tenant_id = match tenant_id_str(tenant) {
                Some(id) => DataValue::String(id),
                None => DataValue::Null,
            };
            let mut tx = self.db.begin().await.map_err(map_err)?;
            let tombstoned = tx
                .fetch_all(Statement::new(
                    r#"
                    SELECT 1 FROM assistant_run_tombstone WHERE run_id = $1 LIMIT 1
                    "#,
                    vec![DataValue::String(state.run_id.clone())],
                ))
                .await
                .map_err(map_err)?;
            if !tombstoned.is_empty() {
                return Err(AssistantStoreError::Storage(format!(
                    "tombstoned: restore blocked for run {}",
                    state.run_id
                )));
            }
            let rows = if let Some(expected) = expected_version {
                tx.fetch_all(Statement::new(
                    r#"
                    UPDATE forge_agent_runs
                       SET conversation_id = $4,
                           version = version + 1,
                           status = $5,
                           envelope = $6,
                           tenant_id = $7,
                           updated_at = NOW()
                     WHERE run_id = $1 AND version = $2
                       AND scope_key = $3 AND actor_user_id = $8
                 RETURNING version
                    "#,
                    vec![
                        DataValue::String(state.run_id.clone()),
                        DataValue::I64(expected as i64),
                        DataValue::String(scope_key.into()),
                        DataValue::String(state.conversation_id.clone()),
                        DataValue::String(status),
                        DataValue::Json(envelope),
                        tenant_id,
                        DataValue::String(actor_user_id.into()),
                    ],
                ))
                .await
                .map_err(map_err)?
            } else {
                tx.fetch_all(Statement::new(
                    r#"
                    INSERT INTO forge_agent_runs
                      (run_id, conversation_id, version, status, envelope,
                       tenant_id, scope_key, actor_user_id, updated_at)
                    VALUES ($1,$2,1,$3,$4,$5,$6,$7,NOW())
                    ON CONFLICT (run_id) DO NOTHING
                 RETURNING version
                    "#,
                    vec![
                        DataValue::String(state.run_id.clone()),
                        DataValue::String(state.conversation_id.clone()),
                        DataValue::String(status),
                        DataValue::Json(envelope),
                        tenant_id,
                        DataValue::String(scope_key.into()),
                        DataValue::String(actor_user_id.into()),
                    ],
                ))
                .await
                .map_err(map_err)?
            };
            let Some(row) = rows.first() else {
                let current = tx
                    .fetch_all(Statement::new(
                        r#"
                        SELECT version, scope_key, actor_user_id
                          FROM forge_agent_runs WHERE run_id = $1
                        "#,
                        vec![DataValue::String(state.run_id.clone())],
                    ))
                    .await
                    .map_err(map_err)?;
                let Some(current) = current.first() else {
                    return Err(AssistantStoreError::VersionConflict {
                        expected: expected_version.unwrap_or(0),
                        actual: 0,
                    });
                };
                if row_str(current, "scope_key")? != scope_key
                    || row_str(current, "actor_user_id")? != actor_user_id
                {
                    return Err(AssistantStoreError::Forbidden);
                }
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_version.unwrap_or(0),
                    actual: row_i64(current, "version")? as u64,
                });
            };
            let next = row_i64(row, "version")? as u64;
            tx.execute(Statement::new(
                r#"
                INSERT INTO assistant_run_control
                  (run_id, tenant_id, scope_key, actor_user_id, cancel_requested)
                VALUES ($1,$2,$3,$4,FALSE)
                ON CONFLICT (run_id) DO NOTHING
                "#,
                vec![
                    DataValue::String(state.run_id.clone()),
                    match tenant_id_str(tenant) {
                        Some(id) => DataValue::String(id),
                        None => DataValue::Null,
                    },
                    DataValue::String(scope_key.into()),
                    DataValue::String(actor_user_id.into()),
                ],
            ))
            .await
            .map_err(map_err)?;
            tx.commit().await.map_err(map_err)?;
            Ok(next)
        })
    }

    fn load_run_state<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<(u64, AgentRunState)>> {
        Box::pin(async move {
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT version, envelope, scope_key, actor_user_id
                      FROM forge_agent_runs WHERE run_id = $1
                    "#,
                    vec![DataValue::String(run_id.into())],
                ))
                .await
                .map_err(map_err)?;
            let Some(row) = rows.first() else {
                return Ok(None);
            };
            if row_str(row, "scope_key")? != scope_key
                || row_str(row, "actor_user_id")? != actor_user_id
            {
                return Err(AssistantStoreError::Forbidden);
            }
            let state: AgentRunState =
                serde_json::from_value(row_json(row, "envelope")?).map_err(map_err)?;
            Ok(Some((row_i64(row, "version")? as u64, state)))
        })
    }

    fn retain_terminal<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
        keep_audit_refs: bool,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let mut tx = self.db.begin().await.map_err(map_err)?;
            let rows = tx
                .fetch_all(Statement::new(
                    r#"
                    SELECT version, envelope, tenant_id, scope_key, actor_user_id
                      FROM forge_agent_runs
                     WHERE run_id = $1
                     FOR UPDATE
                    "#,
                    vec![DataValue::String(run_id.into())],
                ))
                .await
                .map_err(map_err)?;
            let Some(row) = rows.first() else {
                return Err(AssistantStoreError::NotFound);
            };
            if row_str(row, "scope_key")? != scope_key
                || row_str(row, "actor_user_id")? != actor_user_id
            {
                return Err(AssistantStoreError::Forbidden);
            }
            let version = row_i64(row, "version")? as u64;
            let tenant = parse_tenant(row.get("tenant_id"), scope_key)?;
            let mut state: AgentRunState =
                serde_json::from_value(row_json(row, "envelope")?).map_err(map_err)?;
            if !matches!(
                state.status,
                forge_agent::AgentRunStatus::Done
                    | forge_agent::AgentRunStatus::Cancelled
                    | forge_agent::AgentRunStatus::Failed
                    | forge_agent::AgentRunStatus::OutcomeUnknown
            ) {
                return Err(AssistantStoreError::Storage(
                    "retention requires a terminal run".into(),
                ));
            }

            let audit_refs = if keep_audit_refs {
                serde_json::json!({
                    "run_id": run_id,
                    "terminal_status": format!("{:?}", state.status).to_ascii_lowercase(),
                    "tool_call_keys": state.tool_execution_ledger.records.keys().cloned().collect::<Vec<_>>(),
                })
            } else {
                serde_json::json!({})
            };
            tx.execute(Statement::new(
                r#"
                INSERT INTO assistant_run_tombstone
                  (run_id, tenant_id, scope_key, actor_user_id, conversation_id,
                   terminal_status, audit_refs, deleted_at)
                VALUES ($1,$2,$3,$4,$5,$6,$7,NOW())
                ON CONFLICT (run_id) DO UPDATE
                  SET tenant_id = EXCLUDED.tenant_id,
                      scope_key = EXCLUDED.scope_key,
                      actor_user_id = EXCLUDED.actor_user_id,
                      conversation_id = EXCLUDED.conversation_id,
                      terminal_status = EXCLUDED.terminal_status,
                      audit_refs = EXCLUDED.audit_refs,
                      deleted_at = NOW()
                "#,
                vec![
                    DataValue::String(run_id.into()),
                    match tenant_id_str(&tenant) {
                        Some(id) => DataValue::String(id),
                        None => DataValue::Null,
                    },
                    DataValue::String(scope_key.into()),
                    DataValue::String(actor_user_id.into()),
                    DataValue::String(state.conversation_id.clone()),
                    DataValue::String(format!("{:?}", state.status).to_ascii_lowercase()),
                    DataValue::Json(audit_refs),
                ],
            ))
            .await
            .map_err(map_err)?;

            for table in [
                "assistant_run_event",
                "assistant_message",
                "assistant_effect_outbox",
                "assistant_model_attempt",
                "assistant_run_lease",
                "assistant_run_control",
            ] {
                tx.execute(Statement::new(
                    format!("DELETE FROM {table} WHERE run_id = $1"),
                    vec![DataValue::String(run_id.into())],
                ))
                .await
                .map_err(map_err)?;
            }

            state.messages.clear();
            state.tool_execution_ledger.records.clear();
            state.store_version = version.saturating_add(1);
            let envelope = serde_json::to_value(&state).map_err(map_err)?;
            let status = format!("{:?}", state.status).to_ascii_lowercase();
            tx.execute(Statement::new(
                r#"
                UPDATE forge_agent_runs
                   SET version = $2,
                       status = $3,
                       envelope = $4,
                       tenant_id = $5,
                       scope_key = $6,
                       actor_user_id = $7,
                       updated_at = NOW()
                 WHERE run_id = $1
                "#,
                vec![
                    DataValue::String(run_id.into()),
                    DataValue::I64(state.store_version as i64),
                    DataValue::String(status),
                    DataValue::Json(envelope),
                    match tenant_id_str(&tenant) {
                        Some(id) => DataValue::String(id),
                        None => DataValue::Null,
                    },
                    DataValue::String(scope_key.into()),
                    DataValue::String(actor_user_id.into()),
                ],
            ))
            .await
            .map_err(map_err)?;
            tx.commit().await.map_err(map_err)?;
            Ok(())
        })
    }

    fn has_tombstone<'a>(&'a self, run_id: &'a str) -> AssistantStoreFuture<'a, bool> {
        Box::pin(async move {
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT 1 FROM assistant_run_tombstone WHERE run_id = $1 LIMIT 1
                    "#,
                    vec![DataValue::String(run_id.into())],
                ))
                .await
                .map_err(map_err)?;
            Ok(!rows.is_empty())
        })
    }

    fn resolve_run<'a>(
        &'a self,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<crate::agent_store::AssistantResolvedRun>> {
        Box::pin(async move {
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT version, envelope, scope_key, actor_user_id, tenant_id
                      FROM forge_agent_runs WHERE run_id = $1
                    "#,
                    vec![DataValue::String(run_id.into())],
                ))
                .await
                .map_err(map_err)?;
            let Some(row) = rows.first() else {
                return Ok(None);
            };
            let scope_key = row_str(row, "scope_key")?;
            let actor = row_str(row, "actor_user_id")?;
            let tenant = parse_tenant(row.get("tenant_id"), &scope_key)?;
            let state: AgentRunState =
                serde_json::from_value(row_json(row, "envelope")?).map_err(map_err)?;
            Ok(Some((
                row_i64(row, "version")? as u64,
                state,
                scope_key,
                actor,
                tenant,
            )))
        })
    }

    fn list_expired_leases<'a>(
        &'a self,
        now_unix: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<RunLease>> {
        Box::pin(async move {
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT run_id, owner_id, fencing_token,
                           EXTRACT(EPOCH FROM heartbeat_at)::bigint AS heartbeat_at_unix,
                           EXTRACT(EPOCH FROM expires_at)::bigint AS expires_at_unix
                      FROM assistant_run_lease
                     WHERE EXTRACT(EPOCH FROM expires_at)::bigint <= $1
                     ORDER BY expires_at ASC
                     LIMIT $2
                    "#,
                    vec![
                        DataValue::I64(now_unix as i64),
                        DataValue::I64(limit as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                out.push(RunLease {
                    run_id: row_str(&row, "run_id")?,
                    owner_id: row_str(&row, "owner_id")?,
                    fencing_token: row_i64(&row, "fencing_token")? as u64,
                    acquired_at_unix: 0,
                    heartbeat_at_unix: row_i64(&row, "heartbeat_at_unix")? as u64,
                    expires_at_unix: row_i64(&row, "expires_at_unix")? as u64,
                });
            }
            Ok(out)
        })
    }

    fn list_resumable_runs<'a>(
        &'a self,
        now_unix: u64,
        stale_after_secs: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<String>> {
        Box::pin(async move {
            // Status column is Debug-lowercased (`AwaitingModel` → `awaitingmodel`).
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT r.run_id
                      FROM forge_agent_runs r
                      LEFT JOIN assistant_run_lease l ON l.run_id = r.run_id
                     WHERE r.status IN ('awaitingmodel','awaitingtools','running')
                       AND EXTRACT(EPOCH FROM r.updated_at)::bigint
                           <= ($1::bigint - $2::bigint)
                       AND (l.run_id IS NULL
                            OR EXTRACT(EPOCH FROM l.expires_at)::bigint <= $1::bigint)
                     ORDER BY r.updated_at ASC
                     LIMIT $3
                    "#,
                    vec![
                        DataValue::I64(now_unix as i64),
                        DataValue::I64(stale_after_secs as i64),
                        DataValue::I64(limit as i64),
                    ],
                ))
                .await
                .map_err(map_err)?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                out.push(row_str(&row, "run_id")?);
            }
            Ok(out)
        })
    }

    fn mark_inflight_effects_unknown<'a>(
        &'a self,
        older_than_unix: u64,
    ) -> AssistantStoreFuture<'a, u64> {
        Box::pin(async move {
            let res = self
                .db
                .execute(Statement::new(
                    r#"
                    UPDATE assistant_effect_outbox
                       SET status = 'unknown', finished_at = NOW()
                     WHERE status = 'in_flight'
                       AND claimed_at IS NOT NULL
                       AND EXTRACT(EPOCH FROM claimed_at)::bigint <= $1
                    "#,
                    vec![DataValue::I64(older_than_unix as i64)],
                ))
                .await
                .map_err(map_err)?;
            Ok(res.rows_affected)
        })
    }

    fn mark_inflight_attempts_interrupted<'a>(
        &'a self,
        older_than_unix: u64,
    ) -> AssistantStoreFuture<'a, u64> {
        Box::pin(async move {
            let res = self
                .db
                .execute(Statement::new(
                    r#"
                    UPDATE assistant_model_attempt
                       SET status = 'interrupted', finished_at = NOW()
                     WHERE status = 'in_flight'
                       AND EXTRACT(EPOCH FROM started_at)::bigint <= $1
                    "#,
                    vec![DataValue::I64(older_than_unix as i64)],
                ))
                .await
                .map_err(map_err)?;
            Ok(res.rows_affected)
        })
    }

    fn notify_run_wake<'a>(&'a self, run_id: &'a str) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move { pg_notify_run_wake(&self.db, run_id).await })
    }
}

impl ModelAttemptStore for PgAssistantAgentStore {
    fn begin_attempt<'a>(&'a self, attempt: ModelAttempt) -> VersionedStoreFuture<'a, ()> {
        Box::pin(async move {
            self.db
                .execute(Statement::new(
                    r#"
                    INSERT INTO assistant_model_attempt
                      (run_id, turn, attempt_id, status, started_at, finished_at)
                    VALUES ($1,$2,$3,$4,to_timestamp($5),NULL)
                    "#,
                    vec![
                        DataValue::String(attempt.run_id),
                        DataValue::I64(i64::from(attempt.turn)),
                        DataValue::String(attempt.attempt_id),
                        DataValue::String(attempt_status_str(attempt.status).into()),
                        DataValue::I64(attempt.started_at_unix as i64),
                    ],
                ))
                .await
                .map_err(|error| AgentContractError::Message(error.to_string()))?;
            Ok(())
        })
    }

    fn finish_attempt<'a>(
        &'a self,
        run_id: &'a str,
        attempt_id: &'a str,
        status: ModelAttemptStatus,
        finished_at_unix: u64,
    ) -> VersionedStoreFuture<'a, ()> {
        Box::pin(async move {
            let result = self
                .db
                .execute(Statement::new(
                    r#"
                    UPDATE assistant_model_attempt
                       SET status = $1, finished_at = to_timestamp($2)
                     WHERE run_id = $3 AND attempt_id = $4
                    "#,
                    vec![
                        DataValue::String(attempt_status_str(status).into()),
                        DataValue::I64(finished_at_unix as i64),
                        DataValue::String(run_id.into()),
                        DataValue::String(attempt_id.into()),
                    ],
                ))
                .await
                .map_err(|error| AgentContractError::Message(error.to_string()))?;
            if result.rows_affected == 0 {
                return Err(AgentContractError::Message(format!(
                    "model attempt `{attempt_id}` not found"
                )));
            }
            Ok(())
        })
    }

    fn mark_interrupted<'a>(&'a self, run_id: &'a str) -> VersionedStoreFuture<'a, Vec<String>> {
        Box::pin(async move {
            let rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    UPDATE assistant_model_attempt
                       SET status = 'interrupted', finished_at = NOW()
                     WHERE run_id = $1 AND status = 'in_flight'
                 RETURNING attempt_id
                    "#,
                    vec![DataValue::String(run_id.into())],
                ))
                .await
                .map_err(|error| AgentContractError::Message(error.to_string()))?;
            rows.iter()
                .map(|row| {
                    row_str(row, "attempt_id")
                        .map_err(|error| AgentContractError::Message(error.to_string()))
                })
                .collect()
        })
    }
}
