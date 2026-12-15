use super::*;

impl ControlPlaneStore {
    pub async fn upsert_deployment(
        &self,
        dep: &ModelDeployment,
        expected_version: Option<u64>,
    ) -> StoreResult<u64> {
        let endpoint = serde_json::to_value(&dep.endpoint)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let capabilities = serde_json::to_value(&dep.capabilities)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let billing = serde_json::to_value(&dep.billing)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let params = serde_json::to_value(&dep.default_params)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let conformance = serde_json::to_value(dep.conformance)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let conformance_str = conformance.as_str().unwrap_or("unknown").to_string();
        match expected_version {
            None => {
                let row = sqlx::query(
                    r#"INSERT INTO forge_ai_model_deployment
                       (id, alias, connection_id, upstream_model, operation, enabled,
                        endpoint, capabilities, billing, default_params, conformance, version)
                       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,1)
                       ON CONFLICT (id) DO UPDATE SET
                         alias=EXCLUDED.alias,
                         connection_id=EXCLUDED.connection_id,
                         upstream_model=EXCLUDED.upstream_model,
                         operation=EXCLUDED.operation,
                         enabled=EXCLUDED.enabled,
                         endpoint=EXCLUDED.endpoint,
                         capabilities=EXCLUDED.capabilities,
                         billing=EXCLUDED.billing,
                         default_params=EXCLUDED.default_params,
                         conformance=EXCLUDED.conformance,
                         version=forge_ai_model_deployment.version+1
                       RETURNING version"#,
                )
                .bind(&dep.id)
                .bind(&dep.alias)
                .bind(&dep.connection_id)
                .bind(&dep.upstream_model)
                .bind(dep.operation.as_str())
                .bind(dep.enabled)
                .bind(endpoint)
                .bind(capabilities)
                .bind(billing)
                .bind(params)
                .bind(conformance_str)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_db)?;
                Ok(row.get::<i64, _>("version") as u64)
            }
            Some(v) => {
                let res = sqlx::query(
                    r#"UPDATE forge_ai_model_deployment
                       SET alias=$2, connection_id=$3, upstream_model=$4, operation=$5, enabled=$6,
                           endpoint=$7, capabilities=$8, billing=$9, default_params=$10,
                           conformance=$11, version=version+1
                       WHERE id=$1 AND version=$12"#,
                )
                .bind(&dep.id)
                .bind(&dep.alias)
                .bind(&dep.connection_id)
                .bind(&dep.upstream_model)
                .bind(dep.operation.as_str())
                .bind(dep.enabled)
                .bind(endpoint)
                .bind(capabilities)
                .bind(billing)
                .bind(params)
                .bind(conformance_str)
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

    pub async fn upsert_route(
        &self,
        route: &RouteDefinition,
        expected_version: Option<u64>,
    ) -> StoreResult<u64> {
        let tenant = route.tenant_id.as_deref();
        let requirements = serde_json::to_value(&route.requirements)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let params = serde_json::to_value(&route.params)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let prompt_binding = match &route.prompt_binding {
            Some(b) => {
                Some(serde_json::to_value(b).map_err(|e| AiError::invalid_request(e.to_string()))?)
            }
            None => None,
        };
        if route.display_name.trim().is_empty() {
            return Err(AiError::invalid_request("display_name is required"));
        }
        let version = match expected_version {
            None => {
                let row = sqlx::query(
                    r#"INSERT INTO forge_ai_route
                       (route_key, tenant_id, display_name, operation, requirements, params,
                        prompt_binding, admission_policy_id, budget_policy_id, version)
                       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,1)
                       ON CONFLICT ON CONSTRAINT forge_ai_route_scope_uniq DO UPDATE SET
                         display_name=EXCLUDED.display_name,
                         operation=EXCLUDED.operation,
                         requirements=EXCLUDED.requirements,
                         params=EXCLUDED.params,
                         prompt_binding=EXCLUDED.prompt_binding,
                         admission_policy_id=EXCLUDED.admission_policy_id,
                         budget_policy_id=EXCLUDED.budget_policy_id,
                         version=forge_ai_route.version+1
                       RETURNING version"#,
                )
                .bind(route.key.as_str())
                .bind(tenant)
                .bind(&route.display_name)
                .bind(route.operation.as_str())
                .bind(&requirements)
                .bind(&params)
                .bind(&prompt_binding)
                .bind(&route.admission)
                .bind(&route.budget_policy_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_db)?;
                row.get::<i64, _>("version") as u64
            }
            Some(v) => {
                let res = sqlx::query(
                    r#"UPDATE forge_ai_route
                       SET display_name=$3, operation=$4, requirements=$5, params=$6,
                           prompt_binding=$7, admission_policy_id=$8, budget_policy_id=$9,
                           version=version+1
                       WHERE route_key=$1 AND tenant_id IS NOT DISTINCT FROM $2 AND version=$10"#,
                )
                .bind(route.key.as_str())
                .bind(tenant)
                .bind(&route.display_name)
                .bind(route.operation.as_str())
                .bind(&requirements)
                .bind(&params)
                .bind(&prompt_binding)
                .bind(&route.admission)
                .bind(&route.budget_policy_id)
                .bind(v as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_db)?;
                if res.rows_affected() == 0 {
                    return Err(stale());
                }
                v + 1
            }
        };

        let mut tx = self.db.pool().begin().await.map_err(map_db)?;
        sqlx::query(
            "DELETE FROM forge_ai_route_target
             WHERE route_key=$1 AND tenant_id IS NOT DISTINCT FROM $2",
        )
        .bind(route.key.as_str())
        .bind(tenant)
            .execute(&mut *tx)
            .await
            .map_err(map_db)?;

        for (idx, target) in route.targets.iter().enumerate() {
            let overrides = serde_json::to_value(&target.param_overrides)
                .map_err(|e| AiError::invalid_request(e.to_string()))?;
            sqlx::query(
                r#"INSERT INTO forge_ai_route_target
                   (route_key, tenant_id, position, deployment_id, enabled, param_overrides)
                   VALUES ($1,$2,$3,$4,$5,$6)"#,
            )
            .bind(route.key.as_str())
            .bind(tenant)
            .bind(idx as i32)
            .bind(&target.deployment_id)
            .bind(target.enabled)
            .bind(overrides)
            .execute(&mut *tx)
            .await
            .map_err(map_db)?;
        }
        tx.commit().await.map_err(map_db)?;
        Ok(version)
    }

    pub async fn delete_deployment(&self, id: &str) -> StoreResult<()> {
        let res = sqlx::query("DELETE FROM forge_ai_model_deployment WHERE id=$1")
            .bind(id)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request("deployment not found"));
        }
        Ok(())
    }

    pub async fn delete_route(&self, route_key: &str, tenant_id: Option<&str>) -> StoreResult<()> {
        let tenant = tenant_id;
        sqlx::query(
            "DELETE FROM forge_ai_route_target
             WHERE route_key=$1 AND tenant_id IS NOT DISTINCT FROM $2",
        )
        .bind(route_key)
        .bind(tenant)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        let res = sqlx::query(
            "DELETE FROM forge_ai_route
             WHERE route_key=$1 AND tenant_id IS NOT DISTINCT FROM $2",
        )
        .bind(route_key)
        .bind(tenant)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request("route not found"));
        }
        Ok(())
    }

    pub async fn load_deployment_billing(&self, id: &str) -> StoreResult<BillingScheme> {
        let row = sqlx::query("SELECT billing FROM forge_ai_model_deployment WHERE id=$1")
            .bind(id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_db)?
            .ok_or_else(|| AiError::invalid_request("deployment not found"))?;
        let billing: Value = row.get("billing");
        serde_json::from_value(billing)
            .map_err(|e| AiError::invalid_request(format!("billing decode: {e}")))
    }
}
