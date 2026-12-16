use super::*;

#[derive(Clone)]
pub struct PgMediaJobSink {
    db: PgDatabase,
}

impl PgMediaJobSink {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}

impl MediaJobSink for PgMediaJobSink {
    fn create(&self, state: MediaJobState) -> Result<(), AiError> {
        let pool = self.db.pool().clone();
        let fut = async move {
            let output = state
                .output
                .as_ref()
                .map(serde_json::to_value)
                .transpose()
                .map_err(|e| AiError::invalid_request(e.to_string()))?;
            let status = serde_json::to_value(state.status)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_else(|| "accepted".into());
            sqlx::query(
                r#"INSERT INTO forge_ai_media_job
                   (tenant_key, route, invocation_id, job_id, tenant_id, status, output, error_code, updated_at_unix_ms)
                   VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)"#,
            )
            .bind(tenant_key(state.handle.tenant_id.as_deref()))
            .bind(state.handle.route.as_str())
            .bind(&state.handle.invocation_id)
            .bind(&state.handle.job_id)
            .bind(&state.handle.tenant_id)
            .bind(status)
            .bind(output)
            .bind(&state.error_code)
            .bind(now_unix_ms())
            .execute(&pool)
            .await
            .map_err(map_db)?;
            Ok(())
        };
        futures_executor_block_on(fut)
    }

    fn update(&self, state: MediaJobState) -> Result<(), AiError> {
        let pool = self.db.pool().clone();
        let fut = async move {
            let output = state
                .output
                .as_ref()
                .map(serde_json::to_value)
                .transpose()
                .map_err(|e| AiError::invalid_request(e.to_string()))?;
            let status = serde_json::to_value(state.status)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_else(|| "running".into());
            let res = sqlx::query(
                r#"UPDATE forge_ai_media_job
                   SET status=$5, output=$6, error_code=$7, updated_at_unix_ms=$8
                   WHERE tenant_key=$1 AND route=$2 AND invocation_id=$3 AND job_id=$4"#,
            )
            .bind(tenant_key(state.handle.tenant_id.as_deref()))
            .bind(state.handle.route.as_str())
            .bind(&state.handle.invocation_id)
            .bind(&state.handle.job_id)
            .bind(status)
            .bind(output)
            .bind(&state.error_code)
            .bind(now_unix_ms())
            .execute(&pool)
            .await
            .map_err(map_db)?;
            if res.rows_affected() == 0 {
                return Err(AiError::invalid_request("unknown media job"));
            }
            Ok(())
        };
        futures_executor_block_on(fut)
    }

    fn get(&self, handle: &MediaJobHandle) -> Result<MediaJobState, AiError> {
        let pool = self.db.pool().clone();
        let handle = handle.clone();
        let fut = async move {
            let row = sqlx::query(
                r#"SELECT tenant_id, route, invocation_id, job_id, status, output, error_code
                   FROM forge_ai_media_job
                   WHERE tenant_key=$1 AND route=$2 AND invocation_id=$3 AND job_id=$4"#,
            )
            .bind(tenant_key(handle.tenant_id.as_deref()))
            .bind(handle.route.as_str())
            .bind(&handle.invocation_id)
            .bind(&handle.job_id)
            .fetch_optional(&pool)
            .await
            .map_err(map_db)?
            .ok_or_else(|| {
                AiError::new(
                    error_codes::AI_INVALID_REQUEST,
                    "media job handle not found for tenant/route",
                )
            })?;
            let status: String = row.get("status");
            let output: Option<Value> = row.get("output");
            Ok(MediaJobState {
                handle: MediaJobHandle {
                    invocation_id: row.get("invocation_id"),
                    job_id: row.get("job_id"),
                    tenant_id: row.get("tenant_id"),
                    route: RouteKey::parse(row.get::<String, _>("route").as_str())
                        .map_err(|e| AiError::invalid_request(e.to_string()))?,
                },
                status: serde_json::from_value(Value::String(status))
                    .unwrap_or(MediaJobStatus::Accepted),
                output: output
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(|e| AiError::invalid_request(e.to_string()))?,
                error_code: row.get("error_code"),
            })
        };
        futures_executor_block_on(fut)
    }
}

