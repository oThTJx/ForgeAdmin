use super::*;

impl ControlPlaneStore {
    pub async fn upsert_rate_limit_policy(
        &self,
        id: &str,
        policy: &RateLimitPolicy,
        expected_version: Option<u64>,
    ) -> StoreResult<u64> {
        let json =
            serde_json::to_value(policy).map_err(|e| AiError::invalid_request(e.to_string()))?;
        match expected_version {
            None => {
                let row = sqlx::query(
                    r#"INSERT INTO forge_ai_rate_limit_policy (id, version, policy)
                       VALUES ($1,1,$2)
                       ON CONFLICT (id) DO UPDATE SET
                         policy=EXCLUDED.policy,
                         version=forge_ai_rate_limit_policy.version+1
                       RETURNING version"#,
                )
                .bind(id)
                .bind(json)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_db)?;
                Ok(row.get::<i64, _>("version") as u64)
            }
            Some(v) => {
                let res = sqlx::query(
                    r#"UPDATE forge_ai_rate_limit_policy
                       SET policy=$2, version=version+1 WHERE id=$1 AND version=$3"#,
                )
                .bind(id)
                .bind(json)
                .bind(v as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_db)?;
                if res.rows_affected() == 0 {
                    return Err(stale());
                }
                Ok(v + 1)
            }
        }
    }

    pub async fn upsert_budget_policy(
        &self,
        record: &BudgetPolicyRecord,
        expected_version: Option<u64>,
    ) -> StoreResult<u64> {
        let thresholds = serde_json::to_value(&record.alert_thresholds_bps)
            .unwrap_or_else(|_| Value::Array(Vec::new()));
        let now = now_unix_ms();
        match expected_version {
            None => {
                let row = sqlx::query(
                    r#"INSERT INTO forge_ai_budget_policy
                       (id, version, name, tenant_id, route, description, budget_window,
                        budget_micros, hard_stop, alert_thresholds_bps, status,
                        created_at_unix_ms, updated_at_unix_ms)
                       VALUES ($1,1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$11)
                       ON CONFLICT (id) DO UPDATE SET
                         name=EXCLUDED.name,
                         tenant_id=EXCLUDED.tenant_id,
                         route=EXCLUDED.route,
                         description=EXCLUDED.description,
                         budget_window=EXCLUDED.budget_window,
                         budget_micros=EXCLUDED.budget_micros,
                         hard_stop=EXCLUDED.hard_stop,
                         alert_thresholds_bps=EXCLUDED.alert_thresholds_bps,
                         status=EXCLUDED.status,
                         updated_at_unix_ms=EXCLUDED.updated_at_unix_ms,
                         version=forge_ai_budget_policy.version+1
                       RETURNING version"#,
                )
                .bind(&record.id)
                .bind(record.name.trim())
                .bind(&record.scope.tenant_id)
                .bind(&record.scope.route)
                .bind(&record.description)
                .bind(record.budget_window.as_str())
                .bind(record.limit_micros as i64)
                .bind(record.hard_stop)
                .bind(&thresholds)
                .bind(record.status.as_str())
                .bind(now)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_db)?;
                Ok(row.get::<i64, _>("version") as u64)
            }
            Some(v) => {
                let res = sqlx::query(
                    r#"UPDATE forge_ai_budget_policy
                       SET name=$2, tenant_id=$3, route=$4, description=$5,
                           budget_window=$6, budget_micros=$7, hard_stop=$8,
                           alert_thresholds_bps=$9, status=$10, updated_at_unix_ms=$11,
                           version=version+1
                       WHERE id=$1 AND version=$12"#,
                )
                .bind(&record.id)
                .bind(record.name.trim())
                .bind(&record.scope.tenant_id)
                .bind(&record.scope.route)
                .bind(&record.description)
                .bind(record.budget_window.as_str())
                .bind(record.limit_micros as i64)
                .bind(record.hard_stop)
                .bind(&thresholds)
                .bind(record.status.as_str())
                .bind(now)
                .bind(v as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_db)?;
                if res.rows_affected() == 0 {
                    return Err(stale());
                }
                Ok(v + 1)
            }
        }
    }

    pub async fn delete_rate_limit_policy(&self, id: &str) -> StoreResult<()> {
        let res = sqlx::query("DELETE FROM forge_ai_rate_limit_policy WHERE id=$1")
            .bind(id)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request("rate limit policy not found"));
        }
        Ok(())
    }

    pub async fn delete_budget_policy(&self, id: &str) -> StoreResult<()> {
        let res = sqlx::query("DELETE FROM forge_ai_budget_policy WHERE id=$1")
            .bind(id)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request("budget policy not found"));
        }
        Ok(())
    }
}
