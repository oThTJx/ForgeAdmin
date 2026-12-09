//! PostgreSQL `AssistantAgentStore` (product durable path).

#![cfg(feature = "postgres")]

use std::time::{SystemTime, UNIX_EPOCH};

use forge_contracts::agent::{AgentRole, AgentRunState, EffectStatus, PendingEffect};
use forge_contracts::capability::TenantScope;
use forge_data::{Executor, Statement, Transaction, Value as DataValue};
use forge_data_postgres::PgDatabase;
use forge_kernel::core::TenantId;
use serde_json::Value;

use crate::agent_store::{
    AssistantAgentStore, AssistantMessage, AssistantRunEvent, AssistantStoreError, AssistantThread,
    AssistantStoreFuture, RunLease,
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

fn tenant_id_str(tenant: &TenantScope) -> Option<String> {
    tenant.as_tenant_id().map(|id| id.as_str().to_string())
}

fn parse_tenant(raw: Option<&DataValue>, scope_key: &str) -> Result<TenantScope, AssistantStoreError> {
    match raw {
        None | Some(DataValue::Null) => {
            if scope_key == "single-tenant" || scope_key.is_empty() {
                Ok(TenantScope::SingleTenant)
            } else if let Some(rest) = scope_key.strip_prefix("tenant:") {
                TenantId::new(rest)
                    .map(TenantScope::Tenant)
                    .map_err(|e| AssistantStoreError::Storage(e.to_string()))
            } else {
                Ok(TenantScope::SingleTenant)
            }
        }
        Some(DataValue::String(s)) if s.trim().is_empty() => Ok(TenantScope::SingleTenant),
        Some(DataValue::String(s)) => TenantId::new(s)
            .map(TenantScope::Tenant)
            .map_err(|e| AssistantStoreError::Storage(e.to_string())),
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

fn parse_role(raw: &str) -> Result<AgentRole, AssistantStoreError> {
    match raw {
        "system" => Ok(AgentRole::System),
        "user" => Ok(AgentRole::User),
        "assistant" => Ok(AgentRole::Assistant),
        "tool" => Ok(AgentRole::Tool),
        other => Err(AssistantStoreError::Storage(format!("unknown role {other}"))),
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
                       summary, active_run_id, version
                  FROM assistant_thread
                 WHERE scope_key = $1 AND actor_user_id = $2
                   AND audience = $3 AND conversation_id = $4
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
                    SELECT conversation_id, scope_key, actor_user_id, message_seq, role,
                           payload, run_id, EXTRACT(EPOCH FROM created_at)::bigint AS at_unix
                      FROM assistant_message
                     WHERE scope_key = $1 AND actor_user_id = $2
                       AND conversation_id = $3 AND message_seq > $4
                     ORDER BY message_seq ASC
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

    fn save_event<'a>(
        &'a self,
        event: AssistantRunEvent,
        expected_seq: u64,
    ) -> AssistantStoreFuture<'a, AssistantRunEvent> {
        Box::pin(async move {
            if event.seq != expected_seq {
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_seq,
                    actual: event.seq,
                });
            }
            let max_rows = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT COALESCE(MAX(seq), 0)::bigint AS m
                      FROM assistant_run_event WHERE run_id = $1
                    "#,
                    vec![DataValue::String(event.run_id.clone())],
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
            let payload = serde_json::to_value(&event.kind)
                .map_err(|e| AssistantStoreError::Storage(e.to_string()))?;
            let kind_tag = payload
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("event")
                .to_string();
            let res = self
                .db
                .execute(Statement::new(
                    r#"
                    INSERT INTO assistant_run_event
                      (run_id, tenant_id, scope_key, actor_user_id, conversation_id,
                       seq, kind, payload)
                    VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                    ON CONFLICT DO NOTHING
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
                        DataValue::I64(event.seq as i64),
                        DataValue::String(kind_tag),
                        DataValue::Json(payload),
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
            let max_rows = self
                .db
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
            for msg in &state.messages {
                seq += 1;
                let payload = serde_json::to_value(msg).map_err(map_err)?;
                self.db
                    .execute(Statement::new(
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
            let rows = self
                .db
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
            let Some(row) = rows.first() else {
                return Err(AssistantStoreError::NotFound);
            };
            thread.active_run_id = None;
            thread.version = row_i64(row, "version")? as u64;
            thread.summary = summary;
            Ok(())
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

    fn is_cancel_requested<'a>(
        &'a self,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, bool> {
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
            for _ in 0..100 {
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
            Err(AssistantStoreError::NotFound)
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

    fn enqueue_effects<'a>(
        &'a self,
        effects: Vec<PendingEffect>,
    ) -> AssistantStoreFuture<'a, ()> {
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

            let max_rows = tx
                .fetch_all(Statement::new(
                    r#"
                    SELECT COALESCE(MAX(seq), 0)::bigint AS m
                      FROM assistant_run_event WHERE run_id = $1
                    "#,
                    vec![DataValue::String(stored.run_id.clone())],
                ))
                .await
                .map_err(map_err)?;
            let mut seq = max_rows
                .first()
                .map(|r| row_i64(r, "m"))
                .transpose()?
                .unwrap_or(0)
                .saturating_add(1) as u64;
            for kind in events {
                let payload = serde_json::to_value(&kind).map_err(map_err)?;
                let kind_tag = payload
                    .get("kind")
                    .and_then(|v| v.as_str())
                    .unwrap_or("event")
                    .to_string();
                let res = tx
                    .execute(Statement::new(
                        r#"
                        INSERT INTO assistant_run_event
                          (run_id, tenant_id, scope_key, actor_user_id, conversation_id,
                           seq, kind, payload)
                        VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                        ON CONFLICT DO NOTHING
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
                            DataValue::I64(seq as i64),
                            DataValue::String(kind_tag),
                            DataValue::Json(payload),
                        ],
                    ))
                    .await
                    .map_err(map_err)?;
                if res.rows_affected == 0 {
                    return Err(AssistantStoreError::VersionConflict {
                        expected: seq,
                        actual: seq,
                    });
                }
                seq = seq.saturating_add(1);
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
            let existing = self
                .db
                .fetch_all(Statement::new(
                    r#"
                    SELECT version, scope_key, actor_user_id
                      FROM forge_agent_runs WHERE run_id = $1
                    "#,
                    vec![DataValue::String(state.run_id.clone())],
                ))
                .await
                .map_err(map_err)?;
            let next = match existing.first() {
                None => {
                    if expected_version.is_some_and(|v| v != 0) {
                        return Err(AssistantStoreError::VersionConflict {
                            expected: expected_version.unwrap_or(0),
                            actual: 0,
                        });
                    }
                    1u64
                }
                Some(row) => {
                    if row_str(row, "scope_key")? != scope_key
                        || row_str(row, "actor_user_id")? != actor_user_id
                    {
                        return Err(AssistantStoreError::Forbidden);
                    }
                    let ver = row_i64(row, "version")? as u64;
                    if expected_version.is_some_and(|e| e != ver) {
                        return Err(AssistantStoreError::VersionConflict {
                            expected: expected_version.unwrap_or(0),
                            actual: ver,
                        });
                    }
                    ver.saturating_add(1)
                }
            };
            let envelope = serde_json::to_value(state).map_err(map_err)?;
            let status = format!("{:?}", state.status).to_ascii_lowercase();
            self.db
                .execute(Statement::new(
                    r#"
                    INSERT INTO forge_agent_runs
                      (run_id, conversation_id, version, status, envelope,
                       tenant_id, scope_key, actor_user_id, updated_at)
                    VALUES ($1,$2,$3,$4,$5,$6,$7,$8,NOW())
                    ON CONFLICT (run_id) DO UPDATE
                      SET conversation_id = EXCLUDED.conversation_id,
                          version = EXCLUDED.version,
                          status = EXCLUDED.status,
                          envelope = EXCLUDED.envelope,
                          tenant_id = EXCLUDED.tenant_id,
                          scope_key = EXCLUDED.scope_key,
                          actor_user_id = EXCLUDED.actor_user_id,
                          updated_at = NOW()
                    "#,
                    vec![
                        DataValue::String(state.run_id.clone()),
                        DataValue::String(state.conversation_id.clone()),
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
            self.db
                .execute(Statement::new(
                    r#"
                    INSERT INTO assistant_run_control
                      (run_id, tenant_id, scope_key, actor_user_id, cancel_requested)
                    VALUES ($1,$2,$3,$4,FALSE)
                    ON CONFLICT (run_id) DO NOTHING
                    "#,
                    vec![
                        DataValue::String(state.run_id.clone()),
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
            let loaded = self
                .load_run_state(actor_user_id, scope_key, run_id)
                .await?;
            let Some((ver, mut state)) = loaded else {
                return Err(AssistantStoreError::NotFound);
            };
            let _ = keep_audit_refs;
            self.db
                .execute(Statement::new(
                    "DELETE FROM assistant_run_event WHERE run_id = $1",
                    vec![DataValue::String(run_id.into())],
                ))
                .await
                .map_err(map_err)?;
            self.db
                .execute(Statement::new(
                    "DELETE FROM assistant_message WHERE run_id = $1",
                    vec![DataValue::String(run_id.into())],
                ))
                .await
                .map_err(map_err)?;
            state.messages.clear();
            state.tool_execution_ledger.records.clear();
            let tenant = TenantScope::SingleTenant;
            let _ = self
                .save_run_state(scope_key, actor_user_id, &tenant, &state, Some(ver))
                .await?;
            Ok(())
        })
    }

    fn resolve_run<'a>(
        &'a self,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<(u64, AgentRunState, String, String, TenantScope)>> {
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
