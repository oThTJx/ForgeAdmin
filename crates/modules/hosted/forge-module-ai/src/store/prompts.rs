use super::*;

impl ControlPlaneStore {
    pub async fn upsert_prompt_header(
        &self,
        prompt_key: &str,
        display_name: &str,
        variables: &[PromptVariable],
    ) -> StoreResult<()> {
        if display_name.trim().is_empty() {
            return Err(AiError::invalid_request("display_name is required"));
        }
        let variables =
            serde_json::to_value(variables).map_err(|e| AiError::invalid_request(e.to_string()))?;
        sqlx::query(
            r#"INSERT INTO forge_ai_prompt (prompt_key, display_name, variables, version)
               VALUES ($1,$2,$3,1)
               ON CONFLICT (prompt_key) DO UPDATE SET
                 display_name = EXCLUDED.display_name,
                 variables = EXCLUDED.variables"#,
        )
        .bind(prompt_key)
        .bind(display_name)
        .bind(variables)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(())
    }

    /// Insert or update a draft version. Published/archived versions are
    /// immutable: the `WHERE` clause makes a conflicting update affect no row
    /// and the caller fails closed.
    pub async fn upsert_prompt_draft(
        &self,
        prompt_key: &str,
        version_id: &str,
        messages: Value,
        content_hash: &str,
        created_by: &str,
    ) -> StoreResult<()> {
        let res = sqlx::query(
            r#"INSERT INTO forge_ai_prompt_version
               (prompt_key, version_id, status, messages, fragments, content_hash, created_by)
               VALUES ($1,$2,'draft',$3,'[]'::jsonb,$4,$5)
               ON CONFLICT (prompt_key, version_id) DO UPDATE SET
                 messages = EXCLUDED.messages,
                 content_hash = EXCLUDED.content_hash
               WHERE forge_ai_prompt_version.status = 'draft'"#,
        )
        .bind(prompt_key)
        .bind(version_id)
        .bind(messages)
        .bind(content_hash)
        .bind(created_by)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request(format!(
                "prompt version `{prompt_key}@{version_id}` is not a draft"
            )));
        }
        Ok(())
    }

    /// Seed/bootstrap insert: keeps the first row for a version id.
    pub async fn insert_prompt_version(
        &self,
        prompt_key: &str,
        version_id: &str,
        status: &str,
        messages: Value,
        content_hash: &str,
        created_by: &str,
    ) -> StoreResult<()> {
        // Draft re-saves are idempotent: keep the first row for a version_id.
        sqlx::query(
            r#"INSERT INTO forge_ai_prompt_version
               (prompt_key, version_id, status, messages, fragments, content_hash, created_by)
               VALUES ($1,$2,$3,$4,'[]'::jsonb,$5,$6)
               ON CONFLICT (prompt_key, version_id) DO NOTHING"#,
        )
        .bind(prompt_key)
        .bind(version_id)
        .bind(status)
        .bind(messages)
        .bind(content_hash)
        .bind(created_by)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(())
    }

    pub async fn publish_prompt_version(
        &self,
        prompt_key: &str,
        version_id: &str,
        content_hash: &str,
    ) -> StoreResult<()> {
        let res = sqlx::query(
            r#"UPDATE forge_ai_prompt_version
               SET status='published', published_at_unix_ms=$3, content_hash=$4
               WHERE prompt_key=$1 AND version_id=$2 AND status='draft'"#,
        )
        .bind(prompt_key)
        .bind(version_id)
        .bind(now_unix_ms())
        .bind(content_hash)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request(
                "prompt version not draft or missing",
            ));
        }
        sqlx::query("UPDATE forge_ai_prompt SET active_version=$2 WHERE prompt_key=$1")
            .bind(prompt_key)
            .bind(version_id)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        Ok(())
    }

    pub async fn update_prompt_version_messages(
        &self,
        prompt_key: &str,
        version_id: &str,
        messages: Value,
    ) -> StoreResult<()> {
        let row = sqlx::query(
            "SELECT status FROM forge_ai_prompt_version WHERE prompt_key=$1 AND version_id=$2",
        )
        .bind(prompt_key)
        .bind(version_id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(map_db)?;
        let Some(row) = row else {
            return Err(AiError::invalid_request("prompt version not found"));
        };
        let status: String = row.get("status");
        if status == "published" || status == "archived" {
            return Err(AiError::invalid_request(
                "published prompt versions are immutable",
            ));
        }
        sqlx::query(
            "UPDATE forge_ai_prompt_version SET messages=$3 WHERE prompt_key=$1 AND version_id=$2",
        )
        .bind(prompt_key)
        .bind(version_id)
        .bind(messages)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(())
    }

    pub async fn load_candidate(&self) -> StoreResult<ControlPlaneCandidate> {
        let mut candidate = ControlPlaneCandidate::default();

        let conn_rows = sqlx::query(
            r#"SELECT id, preset_id, display_name, base_url, enabled
               FROM forge_ai_provider_connection
               WHERE data_scope = 'deployment' AND tenant_id IS NULL
               ORDER BY id"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        for row in conn_rows {
            let id: String = row.get("id");
            candidate.connections.insert(
                id.clone(),
                ProviderConnection {
                    id,
                    preset_id: row.get("preset_id"),
                    display_name: row.get("display_name"),
                    base_url: row.get("base_url"),
                    enabled: row.get("enabled"),
                },
            );
        }

        let dep_rows = sqlx::query(
            r#"SELECT id, alias, connection_id, upstream_model, operation, enabled,
                      endpoint, capabilities, billing, default_params, conformance
               FROM forge_ai_model_deployment"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        for row in dep_rows {
            let id: String = row.get("id");
            let operation: String = row.get("operation");
            let endpoint: Value = row.get("endpoint");
            let capabilities: Value = row.get("capabilities");
            let billing: Value = row.get("billing");
            let default_params: Value = row.get("default_params");
            let conformance: String = row.get("conformance");
            let billing: BillingScheme = serde_json::from_value(billing)
                .map_err(|e| AiError::invalid_request(format!("billing decode: {e}")))?;
            candidate.deployments.insert(
                id.clone(),
                ModelDeployment {
                    id,
                    alias: row.get("alias"),
                    connection_id: row.get("connection_id"),
                    upstream_model: row.get("upstream_model"),
                    operation: serde_json::from_value(Value::String(operation))
                        .map_err(|e| AiError::invalid_request(e.to_string()))?,
                    enabled: row.get("enabled"),
                    endpoint: serde_json::from_value(endpoint)
                        .map_err(|e| AiError::invalid_request(e.to_string()))?,
                    capabilities: serde_json::from_value(capabilities).unwrap_or_default(),
                    billing,
                    default_params: serde_json::from_value(default_params).unwrap_or_default(),
                    conformance: serde_json::from_value(Value::String(conformance))
                        .unwrap_or(forge_model::ConformanceState::Unknown),
                },
            );
        }

        let route_rows = sqlx::query(
            r#"SELECT route_key, tenant_id, display_name, operation, requirements, params,
                      prompt_binding, admission_policy_id, budget_policy_id, version
               FROM forge_ai_route"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        for row in route_rows {
            let route_key: String = row.get("route_key");
            let tenant_opt: Option<String> = row.get("tenant_id");
            let targets = sqlx::query(
                r#"SELECT deployment_id, enabled, param_overrides
                   FROM forge_ai_route_target
                   WHERE route_key=$1 AND tenant_id IS NOT DISTINCT FROM $2
                   ORDER BY position"#,
            )
            .bind(&route_key)
            .bind(tenant_opt.as_deref())
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
            let mut route_targets = Vec::new();
            for t in targets {
                let overrides: Value = t.get("param_overrides");
                route_targets.push(RouteTarget {
                    deployment_id: t.get("deployment_id"),
                    enabled: t.get("enabled"),
                    param_overrides: serde_json::from_value(overrides).unwrap_or_default(),
                });
            }
            let requirements: Value = row.get("requirements");
            let params: Value = row.get("params");
            let prompt_binding: Option<Value> = row.get("prompt_binding");
            let operation: String = row.get("operation");
            let display_name: String = row.get("display_name");
            let def = RouteDefinition {
                key: RouteKey::parse(&route_key)
                    .map_err(|e| AiError::invalid_request(e.to_string()))?,
                display_name,
                operation: serde_json::from_value(Value::String(operation))
                    .map_err(|e| AiError::invalid_request(e.to_string()))?,
                targets: route_targets,
                prompt_binding: prompt_binding
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(|e| AiError::invalid_request(e.to_string()))?,
                requirements: serde_json::from_value(requirements).unwrap_or_default(),
                params: serde_json::from_value(params).unwrap_or_default(),
                admission: row.get("admission_policy_id"),
                budget_policy_id: row.get("budget_policy_id"),
                version: row.get::<i64, _>("version") as u64,
                tenant_id: tenant_opt.clone(),
            };
            if let Some(tenant) = tenant_opt {
                candidate.routes.insert_tenant(tenant, def);
            } else {
                candidate.routes.insert_global(def);
            }
        }

        let prompt_rows = sqlx::query("SELECT prompt_key, active_version FROM forge_ai_prompt")
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
        for row in prompt_rows {
            let key: String = row.get("prompt_key");
            candidate.prompts.by_key.insert(
                key.clone(),
                PromptRecord {
                    key,
                    active_version: row.get("active_version"),
                },
            );
        }

        let rate_rows = sqlx::query("SELECT id, version, policy FROM forge_ai_rate_limit_policy")
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
        for row in rate_rows {
            let id: String = row.get("id");
            let policy: Value = row.get("policy");
            candidate.admission_policies.by_id.insert(
                id.clone(),
                AdmissionPolicyRecord {
                    id,
                    version: row.get::<i64, _>("version") as u64,
                    policy: serde_json::from_value(policy).unwrap_or_default(),
                },
            );
        }

        let budget_rows = sqlx::query(
            r#"SELECT id, version, name, tenant_id, route, description, budget_window,
                      budget_micros, hard_stop, alert_thresholds_bps, status,
                      created_at_unix_ms, updated_at_unix_ms
               FROM forge_ai_budget_policy"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        for row in budget_rows {
            let id: String = row.get("id");
            candidate.budget_policies.by_id.insert(
                id.clone(),
                BudgetPolicyRecord {
                    id,
                    version: row.get::<i64, _>("version") as u64,
                    name: row.get("name"),
                    scope: forge_budget::BudgetScope {
                        tenant_id: row.get("tenant_id"),
                        route: row.get("route"),
                    },
                    budget_window: BudgetWindow::parse(
                        row.get::<String, _>("budget_window").as_str(),
                    )
                    .unwrap_or_default(),
                    limit_micros: row.get::<i64, _>("budget_micros").max(0) as u64,
                    hard_stop: row.get("hard_stop"),
                    alert_thresholds_bps: thresholds_from_value(row.get("alert_thresholds_bps")),
                    status: BudgetState::parse(row.get::<String, _>("status").as_str())
                        .unwrap_or_default(),
                    description: row.get("description"),
                    created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms").max(0) as u64,
                    updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms").max(0) as u64,
                },
            );
        }

        Ok(candidate)
    }

    pub async fn publish_candidate(
        &self,
        live: &SnapshotStore,
        candidate: ControlPlaneCandidate,
    ) -> StoreResult<u64> {
        let snapshot = live
            .build(candidate)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let version = snapshot.version;
        live.publish(snapshot);
        sqlx::query(
            r#"INSERT INTO forge_ai_control_plane_meta (id, published_version)
               VALUES (1, $1)
               ON CONFLICT (id) DO UPDATE SET published_version=EXCLUDED.published_version"#,
        )
        .bind(version as i64)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(version)
    }

    pub async fn mark_seed_applied(&self, seed_id: &str, seed_version: u32) -> StoreResult<()> {
        sqlx::query(
            r#"INSERT INTO forge_ai_control_plane_meta (id, published_version, seed_id, seed_version)
               VALUES (1, 0, $1, $2)
               ON CONFLICT (id) DO UPDATE
               SET seed_id=EXCLUDED.seed_id, seed_version=EXCLUDED.seed_version"#,
        )
        .bind(seed_id)
        .bind(seed_version as i32)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(())
    }

    pub async fn delete_prompt(&self, prompt_key: &str) -> StoreResult<()> {
        sqlx::query("DELETE FROM forge_ai_prompt_version WHERE prompt_key=$1")
            .bind(prompt_key)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        sqlx::query("DELETE FROM forge_ai_prompt WHERE prompt_key=$1")
            .bind(prompt_key)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        Ok(())
    }

    pub async fn load_resource_versions(
        &self,
    ) -> StoreResult<(
        BTreeMap<(ConnectionScope, String), u64>,
        BTreeMap<String, u64>,
    )> {
        let mut connections = BTreeMap::new();
        let conn_rows = sqlx::query(
            "SELECT id, data_scope, tenant_id, tenant_product_id, version FROM forge_ai_provider_connection",
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        for row in conn_rows {
            let data_scope: String = row.get("data_scope");
            let tenant_id: Option<String> = row.get("tenant_id");
            let tenant_product_id: Option<String> = row.get("tenant_product_id");
            let scope = scope_from_db(&data_scope, tenant_id, tenant_product_id)?;
            connections.insert(
                (scope, row.get::<String, _>("id")),
                row.get::<i64, _>("version") as u64,
            );
        }
        let mut deployments = BTreeMap::new();
        let dep_rows = sqlx::query("SELECT id, version FROM forge_ai_model_deployment")
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
        for row in dep_rows {
            deployments.insert(
                row.get::<String, _>("id"),
                row.get::<i64, _>("version") as u64,
            );
        }
        Ok((connections, deployments))
    }

    pub async fn load_prompt_admin(&self) -> StoreResult<BTreeMap<String, PromptAdminRecord>> {
        let prompt_rows = sqlx::query(
            "SELECT prompt_key, display_name, active_version, variables FROM forge_ai_prompt",
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        let mut out = BTreeMap::new();
        for row in prompt_rows {
            let key: String = row.get("prompt_key");
            let display_name: String = row.get("display_name");
            let variables: Vec<PromptVariable> =
                serde_json::from_value(row.get("variables")).unwrap_or_default();
            let versions_rows = sqlx::query(
                r#"SELECT version_id, status, content_hash, messages
                   FROM forge_ai_prompt_version
                   WHERE prompt_key=$1
                   ORDER BY version_id"#,
            )
            .bind(&key)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
            let versions = versions_rows
                .into_iter()
                .map(|v| PromptVersionView {
                    version_id: v.get("version_id"),
                    status: v.get("status"),
                    content_hash: v.get("content_hash"),
                    messages: v.get("messages"),
                })
                .collect();
            out.insert(
                key.clone(),
                PromptAdminRecord {
                    key: key.clone(),
                    display_name,
                    active_version: row.get("active_version"),
                    variables,
                    versions,
                },
            );
        }
        Ok(out)
    }

    /// Hydrate the gateway [`PromptStore`] from durable prompt tables.
    pub async fn load_prompt_store(&self) -> StoreResult<PromptStore> {
        let rows = sqlx::query(
            r#"SELECT prompt_key, locale, variables, output_schema, active_version
               FROM forge_ai_prompt"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        let mut store = PromptStore::new();
        for row in rows {
            let key: String = row.get("prompt_key");
            let locale: Option<String> = row.try_get("locale").unwrap_or(None);
            let variables: Vec<PromptVariable> =
                serde_json::from_value(row.get("variables")).unwrap_or_default();
            let output_schema: Option<Value> = row.try_get("output_schema").unwrap_or(None);
            let active_version: Option<String> = row.get("active_version");
            store.upsert_definition(PromptDefinition {
                key: key.clone(),
                locale: locale.clone(),
                variables: variables.clone(),
                output_schema: output_schema.clone(),
                active_version: None,
                allow_extra: false,
            });

            let version_rows = sqlx::query(
                r#"SELECT version_id, status, messages, fragments, content_hash, created_by,
                          output_schema, published_at_unix_ms
                   FROM forge_ai_prompt_version
                   WHERE prompt_key=$1"#,
            )
            .bind(&key)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
            for v in version_rows {
                let status_raw: String = v.get("status");
                let version_id: String = v.get("version_id");
                let published_at = v
                    .try_get::<Option<i64>, _>("published_at_unix_ms")
                    .unwrap_or(None)
                    .map(|ms| ms as u64)
                    .unwrap_or(0);
                let draft = PromptVersion {
                    prompt_key: key.clone(),
                    version: version_id.clone(),
                    status: PromptStatus::Draft,
                    messages: serde_json::from_value(v.get("messages")).map_err(|e| {
                        AiError::invalid_request(format!("prompt messages decode: {e}"))
                    })?,
                    fragments: serde_json::from_value(v.get("fragments"))
                        .unwrap_or_else(|_| Vec::<PromptFragment>::new()),
                    content_hash: v.get("content_hash"),
                    created_by: v.get("created_by"),
                    output_schema: v.try_get("output_schema").unwrap_or(None),
                    published_at_unix_ms: None,
                };
                store.put_draft(draft)?;
                if status_raw == "published" {
                    store.publish(&key, &version_id, published_at)?;
                }
            }
            store.upsert_definition(PromptDefinition {
                key,
                locale,
                variables,
                output_schema,
                active_version,
                allow_extra: false,
            });
        }
        Ok(store)
    }
}
