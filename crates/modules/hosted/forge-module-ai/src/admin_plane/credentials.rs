use super::*;

impl AdminPlane {
    pub async fn list_credentials(
        &self,
        scope: &ConnectionScope,
        connection_id: &str,
    ) -> Result<Vec<CredentialView>, AiError> {
        let creds: Vec<ProviderCredential> = self
            .state
            .lock()
            .expect("admin plane")
            .credentials
            .iter()
            .filter(|((row_scope, _), c)| row_scope == scope && c.connection_id == connection_id)
            .map(|(_, c)| c)
            .cloned()
            .collect();
        let mut out = Vec::with_capacity(creds.len());
        for c in creds {
            let secret_present = self.secrets.resolve(&c.secret_ref).await.is_ok();
            let (health, cooling_until_unix_ms, last_rate_limit_reason) =
                self.credential_health(&c.id);
            out.push(CredentialView {
                id: c.id,
                connection_id: c.connection_id,
                label: c.label,
                priority: c.priority,
                weight: c.weight,
                enabled: c.enabled,
                secret_present,
                secret_ref: c.secret_ref,
                health,
                cooling_until_unix_ms,
                last_rate_limit_reason,
            });
        }
        Ok(out)
    }

    pub(super) fn credential_health(&self, id: &str) -> (String, Option<u64>, Option<String>) {
        match self
            .credential_pool
            .as_ref()
            .and_then(|pool| pool.health(id, now_unix_ms()))
        {
            Some(forge_model::CredentialHealth::Healthy) => ("healthy".into(), None, None),
            Some(forge_model::CredentialHealth::Disabled) => ("disabled".into(), None, None),
            Some(forge_model::CredentialHealth::Cooling { until_unix_ms }) => {
                ("cooling".into(), Some(until_unix_ms), None)
            }
            Some(forge_model::CredentialHealth::Failed { code }) => {
                ("failed".into(), None, Some(code))
            }
            None => ("unknown".into(), None, None),
        }
    }

    pub async fn upsert_credential(
        &self,
        scope: &ConnectionScope,
        mut cred: ProviderCredential,
        secret_value: Option<String>,
    ) -> Result<CredentialView, AiError> {
        cred.id = cred.id.trim().to_string();
        cred.label = cred.label.trim().to_string();
        validate_public_id("credential", &cred.id, 64)?;
        if cred.label.is_empty() {
            return Err(AiError::invalid_request("credential label is required"));
        }
        if cred.weight == 0 {
            return Err(AiError::invalid_request("credential weight must be > 0"));
        }
        // Server-side vault path only — never accept a client-supplied secret_ref.
        cred.secret_ref = credential_vault_ref(&cred.id);
        {
            let state = self.state.lock().expect("admin plane");
            if state.credentials.iter().any(|((row_scope, _), c)| {
                row_scope == scope
                    && c.connection_id == cred.connection_id
                    && c.label.eq_ignore_ascii_case(&cred.label)
                    && c.id != cred.id
            }) {
                return Err(AiError::invalid_request(format!(
                    "duplicate credential label `{}`",
                    cred.label
                )));
            }
            if !state
                .connections
                .contains_key(&(scope.clone(), cred.connection_id.clone()))
            {
                return Err(AiError::invalid_request("unknown connection"));
            }
        }
        // Persist metadata before writing secrets so a failed store upsert cannot
        // leave an orphan vault entry for a credential that never landed.
        if secret_value.is_none() {
            self.secrets.resolve(&cred.secret_ref).await.map_err(|e| {
                AiError::new(
                    error_codes::AI_CREDENTIAL_MISSING,
                    format!("secret missing for credential `{}`: {e}", cred.id),
                )
            })?;
        }
        #[cfg(feature = "postgres")]
        let credential_existed = match &self.store {
            Some(store) => store
                .load_credentials()
                .await?
                .iter()
                .any(|row| row.id == cred.id),
            None => false,
        };
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.upsert_credential(&cred, None).await?;
        }
        if let Some(value) = secret_value {
            if let Err(e) = self
                .secrets
                .put(&cred.secret_ref, SecretString::new(value))
                .await
            {
                #[cfg(feature = "postgres")]
                if !credential_existed {
                    if let Some(store) = &self.store {
                        let _ = store.delete_credential(&cred.id).await;
                    }
                }
                return Err(AiError::new(
                    error_codes::AI_CREDENTIAL_MISSING,
                    format!("secret write failed: {e}"),
                ));
            }
        }
        let secret_present = self.secrets.resolve(&cred.secret_ref).await.is_ok();
        let deployment = matches!(scope, ConnectionScope::Deployment);
        if deployment {
            if let Some(pool) = &self.credential_pool {
                pool.upsert(cred.clone())?;
            }
        }
        let (health, cooling_until_unix_ms, last_rate_limit_reason) =
            self.credential_health(&cred.id);
        let view = CredentialView {
            id: cred.id.clone(),
            connection_id: cred.connection_id.clone(),
            label: cred.label.clone(),
            priority: cred.priority,
            weight: cred.weight,
            enabled: cred.enabled,
            secret_present,
            secret_ref: cred.secret_ref.clone(),
            health,
            cooling_until_unix_ms,
            last_rate_limit_reason,
        };
        self.state
            .lock()
            .expect("admin plane")
            .credentials
            .insert((scope.clone(), cred.id.clone()), cred);
        Ok(view)
    }

    pub async fn delete_credential(
        &self,
        scope: &ConnectionScope,
        connection_id: &str,
        credential_id: &str,
    ) -> Result<(), AiError> {
        let secret_ref = {
            let state = self.state.lock().expect("admin plane");
            match state
                .credentials
                .get(&(scope.clone(), credential_id.to_string()))
            {
                Some(c) if c.connection_id == connection_id => c.secret_ref.clone(),
                _ => return Err(AiError::invalid_request("credential not found")),
            }
        };
        // Vault first — abort if delete fails so metadata cannot orphan a live secret
        // nor leave a dangling row after a partial vault wipe.
        self.secrets.delete(&secret_ref).await.map_err(|e| {
            AiError::new(
                error_codes::AI_CREDENTIAL_MISSING,
                format!("secret delete failed: {e}"),
            )
        })?;
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.delete_credential(credential_id).await?;
        }
        self.state
            .lock()
            .expect("admin plane")
            .credentials
            .remove(&(scope.clone(), credential_id.to_string()));
        if let Some(pool) = &self.credential_pool {
            if matches!(scope, ConnectionScope::Deployment) {
                pool.remove(credential_id);
            }
        }
        Ok(())
    }
}
