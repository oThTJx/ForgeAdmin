use super::*;

#[derive(Clone)]
pub struct PgInvocationSink {
    db: PgDatabase,
}

impl PgInvocationSink {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}

impl InvocationSink for PgInvocationSink {
    fn start(&self, start: InvocationStart) -> Result<(), AiError> {
        // The trusted execution context is the authority: a tenant request must
        // not record an invocation for another (or no) tenant.
        if let Some(active) = forge_kernel::core::current_tenant_id() {
            if start.tenant_id.as_deref() != Some(active.as_str()) {
                return Err(AiError::invalid_request(
                    "ai invocation tenant does not match the request context",
                ));
            }
        }
        let prompt = serde_json::to_value(&start.prompt_snapshot)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let pool = self.db.pool().clone();
        let fut = async move {
            sqlx::query(
                r#"INSERT INTO forge_ai_invocation
                   (invocation_id, request_id, route, operation, control_plane_version,
                    route_version, prompt_snapshot, tenant_id, status, created_at_unix_ms)
                   VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'started',$9)"#,
            )
            .bind(&start.invocation_id)
            .bind(&start.request_id)
            .bind(start.route.as_str())
            .bind(start.operation.as_str())
            .bind(start.control_plane_version as i64)
            .bind(start.route_version as i64)
            .bind(prompt)
            .bind(&start.tenant_id)
            .bind(now_unix_ms())
            .execute(&pool)
            .await
            .map_err(map_db)?;
            Ok(())
        };
        futures_executor_block_on(fut)
    }

    fn record_attempt(&self, attempt: AttemptRecord) -> Result<(), AiError> {
        let pool = self.db.pool().clone();
        let fut = async move {
            sqlx::query(
                r#"INSERT INTO forge_ai_attempt
                   (invocation_id, tenant_id, attempt_index, deployment_id, credential_id,
                    admission_scope, admission_decision, rate_delayed_ms, status,
                    error_code, latency_ms, outcome_unknown)
                   VALUES (
                    $1,
                    (SELECT tenant_id FROM forge_ai_invocation WHERE invocation_id=$1),
                    $2,$3,$4,$5,$6,$7,$8,$9,$10,$11
                   )"#,
            )
            .bind(&attempt.invocation_id)
            .bind(attempt.attempt_index as i32)
            .bind(&attempt.deployment_id)
            .bind(&attempt.credential_id)
            .bind(&attempt.admission_scope)
            .bind(&attempt.admission_decision)
            .bind(attempt.rate_delayed_ms as i64)
            .bind(&attempt.status)
            .bind(&attempt.error_code)
            .bind(attempt.latency_ms as i64)
            .bind(attempt.outcome_unknown)
            .execute(&pool)
            .await
            .map_err(map_db)?;
            Ok(())
        };
        futures_executor_block_on(fut)
    }

    fn finish(&self, finish: InvocationFinish) -> Result<(), AiError> {
        let pool = self.db.pool().clone();
        let fut = async move {
            // First terminal write wins — `accepted` may be revised when a media job settles.
            sqlx::query(
                r#"UPDATE forge_ai_invocation
                   SET status=$2, error_code=$3, cost_micros=$4, finish_reason=$5,
                       finished_at_unix_ms=$6,
                       input_tokens=$7, output_tokens=$8, media_units=$9
                   WHERE invocation_id=$1
                     AND (finished_at_unix_ms IS NULL OR status = 'accepted')"#,
            )
            .bind(&finish.invocation_id)
            .bind(&finish.status)
            .bind(&finish.error_code)
            .bind(finish.cost_micros as i64)
            .bind(&finish.finish_reason)
            .bind(now_unix_ms())
            .bind(finish.input_tokens as i64)
            .bind(finish.output_tokens as i64)
            .bind(finish.media_units as i64)
            .execute(&pool)
            .await
            .map_err(map_db)?;
            Ok(())
        };
        futures_executor_block_on(fut)
    }

    fn lookup(&self, invocation_id: &str) -> Option<InvocationFinish> {
        let pool = self.db.pool().clone();
        let id = invocation_id.to_string();
        let fut = async move {
            let row = sqlx::query(
                r#"SELECT invocation_id, status, error_code, cost_micros, finish_reason,
                          input_tokens, output_tokens, media_units
                     FROM forge_ai_invocation
                    WHERE invocation_id = $1
                      AND finished_at_unix_ms IS NOT NULL"#,
            )
            .bind(&id)
            .fetch_optional(&pool)
            .await
            .ok()??;
            Some(InvocationFinish {
                invocation_id: row.get::<String, _>("invocation_id"),
                status: row.get::<String, _>("status"),
                error_code: row.get::<Option<String>, _>("error_code"),
                cost_micros: row.get::<i64, _>("cost_micros") as u64,
                input_tokens: row.get::<i64, _>("input_tokens") as u64,
                output_tokens: row.get::<i64, _>("output_tokens") as u64,
                media_units: row.get::<i64, _>("media_units") as u64,
                finish_reason: row.get::<Option<String>, _>("finish_reason"),
            })
        };
        futures_executor_block_on(fut)
    }
}

/// Commit start+attempts+finish in one transaction (test helper / batch path).
impl PgInvocationSink {
    pub async fn commit_invocation_atomic(
        &self,
        start: InvocationStart,
        attempts: Vec<AttemptRecord>,
        finish: InvocationFinish,
    ) -> StoreResult<()> {
        let mut tx = self.db.pool().begin().await.map_err(map_db)?;
        let prompt = serde_json::to_value(&start.prompt_snapshot)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        sqlx::query(
            r#"INSERT INTO forge_ai_invocation
               (invocation_id, request_id, route, operation, control_plane_version,
                route_version, prompt_snapshot, tenant_id, status, created_at_unix_ms)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'started',$9)"#,
        )
        .bind(&start.invocation_id)
        .bind(&start.request_id)
        .bind(start.route.as_str())
        .bind(start.operation.as_str())
        .bind(start.control_plane_version as i64)
        .bind(start.route_version as i64)
        .bind(prompt)
        .bind(&start.tenant_id)
        .bind(now_unix_ms())
        .execute(&mut *tx)
        .await
        .map_err(map_db)?;
        for attempt in attempts {
            sqlx::query(
                r#"INSERT INTO forge_ai_attempt
                   (invocation_id, tenant_id, attempt_index, deployment_id, credential_id,
                    admission_scope, admission_decision, rate_delayed_ms, status,
                    error_code, latency_ms, outcome_unknown)
                   VALUES (
                    $1,
                    (SELECT tenant_id FROM forge_ai_invocation WHERE invocation_id=$1),
                    $2,$3,$4,$5,$6,$7,$8,$9,$10,$11
                   )"#,
            )
            .bind(&attempt.invocation_id)
            .bind(attempt.attempt_index as i32)
            .bind(&attempt.deployment_id)
            .bind(&attempt.credential_id)
            .bind(&attempt.admission_scope)
            .bind(&attempt.admission_decision)
            .bind(attempt.rate_delayed_ms as i64)
            .bind(&attempt.status)
            .bind(&attempt.error_code)
            .bind(attempt.latency_ms as i64)
            .bind(attempt.outcome_unknown)
            .execute(&mut *tx)
            .await
            .map_err(map_db)?;
        }
        sqlx::query(
            r#"UPDATE forge_ai_invocation
               SET status=$2, error_code=$3, cost_micros=$4, finish_reason=$5,
                   finished_at_unix_ms=$6,
                   input_tokens=$7, output_tokens=$8, media_units=$9
               WHERE invocation_id=$1"#,
        )
        .bind(&finish.invocation_id)
        .bind(&finish.status)
        .bind(&finish.error_code)
        .bind(finish.cost_micros as i64)
        .bind(&finish.finish_reason)
        .bind(now_unix_ms())
        .bind(finish.input_tokens as i64)
        .bind(finish.output_tokens as i64)
        .bind(finish.media_units as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_db)?;
        tx.commit().await.map_err(map_db)?;
        Ok(())
    }

    pub async fn attempt_count(&self, invocation_id: &str) -> StoreResult<i64> {
        let (count,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM forge_ai_attempt WHERE invocation_id=$1")
                .bind(invocation_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_db)?;
        Ok(count)
    }
}

