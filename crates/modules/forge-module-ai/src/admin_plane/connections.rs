use super::*;

impl AdminPlane {
    pub fn list_connections(&self) -> Vec<ProviderConnection> {
        self.state
            .lock()
            .expect("admin plane")
            .connections
            .values()
            .cloned()
            .collect()
    }

    /// Live OpenAI-compatible `GET {base}/models` probe.
    ///
    /// Requires an enabled credential with a vault secret. Never treats secret
    /// presence alone as success — the provider HTTP response decides.
    pub async fn discover_models(
        &self,
        connection_id: &str,
    ) -> Result<DiscoverModelsResult, AiError> {
        let conn = self
            .list_connections()
            .into_iter()
            .find(|c| c.id == connection_id)
            .ok_or_else(|| AiError::invalid_request("unknown connection"))?;
        // Egress is enforced inside GuardedHttpClient (URL + DNS).

        let mut creds = self.list_credentials(connection_id).await?;
        creds.retain(|c| c.enabled && c.secret_present);
        creds.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
        let cred = creds.into_iter().next().ok_or_else(|| {
            AiError::new(
                error_codes::AI_CREDENTIAL_MISSING,
                "no enabled credential with a secret for live model discovery",
            )
        })?;

        let secret = self.secrets.resolve(&cred.secret_ref).await.map_err(|e| {
            AiError::new(
                error_codes::AI_CREDENTIAL_MISSING,
                format!("secret missing for credential `{}`: {e}", cred.id),
            )
        })?;

        let auth = conn
            .preset_id
            .as_deref()
            .and_then(|id| PresetRegistry::builtins().get(id).map(|p| p.auth))
            .unwrap_or(AuthScheme::Bearer);

        let models = list_openai_compatible_models(&self.http, &conn.base_url, auth, &secret)
            .await?
            .into_iter()
            .map(DiscoveredModelView::from)
            .collect();

        Ok(DiscoverModelsResult {
            connection_id: conn.id,
            credential_id: cred.id,
            auth: match auth {
                AuthScheme::Bearer => "bearer",
                AuthScheme::ApiKeyHeader => "api_key_header",
                AuthScheme::AnthropicApiKey => "anthropic_api_key",
                AuthScheme::AzureApiKey => "azure_api_key",
            }
            .into(),
            models,
        })
    }

    pub async fn upsert_connection(&self, conn: ProviderConnection) -> Result<(), AiError> {
        self.upsert_connection_versioned(conn, None)
            .await
            .map(|_| ())
    }

    pub async fn upsert_connection_versioned(
        &self,
        mut conn: ProviderConnection,
        expected_version: Option<u64>,
    ) -> Result<u64, AiError> {
        conn.id = conn.id.trim().to_string();
        conn.display_name = conn.display_name.trim().to_string();
        conn.base_url = conn.base_url.trim().to_string();
        validate_slug_id("connection", &conn.id)?;
        if conn.display_name.is_empty() {
            return Err(AiError::invalid_request("display_name is required"));
        }
        if let Some(preset_id) = &conn.preset_id {
            if PresetRegistry::builtins().get(preset_id).is_none() {
                return Err(AiError::invalid_request(format!(
                    "unknown provider preset `{preset_id}`"
                )));
            }
        }
        validate_base_url(&conn.base_url, false)?;
        let current = {
            self.state
                .lock()
                .expect("admin plane")
                .connection_versions
                .get(&conn.id)
                .copied()
        };
        check_expected_version(current, expected_version)?;
        #[cfg(feature = "postgres")]
        let next_version = if let Some(store) = &self.store {
            store.upsert_connection(&conn, expected_version).await?
        } else {
            current.map(|version| version + 1).unwrap_or(1)
        };
        #[cfg(not(feature = "postgres"))]
        let next_version = current.map(|version| version + 1).unwrap_or(1);
        let rollback = Some(self.snapshot_state());
        {
            let mut state = self.state.lock().expect("admin plane");
            state.connections.insert(conn.id.clone(), conn.clone());
            state
                .connection_versions
                .insert(conn.id.clone(), next_version);
        }
        self.commit_live(rollback).await?;
        Ok(next_version)
    }

    pub fn connection_version(&self, id: &str) -> Option<u64> {
        self.state
            .lock()
            .expect("admin plane")
            .connection_versions
            .get(id)
            .copied()
    }

    pub async fn delete_connection(&self, id: &str) -> Result<(), AiError> {
        self.delete_connection_versioned(id, None).await
    }

    pub async fn delete_connection_versioned(
        &self,
        id: &str,
        expected_version: Option<u64>,
    ) -> Result<(), AiError> {
        let policy_id = format!("{id}_rate");
        let (removed, remove_policy): (Vec<(String, SecretRef)>, bool) = {
            let state = self.state.lock().expect("admin plane");
            check_expected_version(state.connection_versions.get(id).copied(), expected_version)?;
            if state.deployments.values().any(|d| d.connection_id == id) {
                return Err(AiError::invalid_request(
                    "connection still referenced by deployments",
                ));
            }
            let credentials = state
                .credentials
                .values()
                .filter(|c| c.connection_id == id)
                .map(|c| (c.id.clone(), c.secret_ref.clone()))
                .collect();
            let remove_policy = state.rate_limits.contains_key(&policy_id)
                && !state
                    .routes
                    .iter()
                    .any(|route| route.admission.as_deref() == Some(policy_id.as_str()));
            (credentials, remove_policy)
        };
        for (_, secret_ref) in &removed {
            self.secrets.delete(secret_ref).await.map_err(|e| {
                AiError::new(
                    error_codes::AI_CREDENTIAL_MISSING,
                    format!("secret delete failed: {e}"),
                )
            })?;
        }
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.delete_connection(id).await?;
            if remove_policy {
                store.delete_rate_limit_policy(&policy_id).await?;
            }
        }
        let rollback = Some(self.snapshot_state());
        {
            let mut state = self.state.lock().expect("admin plane");
            state.credentials.retain(|_, c| c.connection_id != id);
            state.connections.remove(id);
            state.connection_versions.remove(id);
            if remove_policy {
                state.rate_limits.remove(&policy_id);
            }
        }
        self.commit_live(rollback).await?;
        if let Some(pool) = &self.credential_pool {
            for (cid, _) in &removed {
                pool.remove(cid);
            }
        }
        Ok(())
    }
}
