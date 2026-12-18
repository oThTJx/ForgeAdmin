use super::*;

impl AdminPlane {
    pub fn list_deployments(&self) -> Vec<ModelDeployment> {
        self.state
            .lock()
            .expect("admin plane")
            .deployments
            .values()
            .cloned()
            .collect()
    }

    pub async fn upsert_deployment(&self, dep: ModelDeployment) -> Result<(), AiError> {
        self.upsert_deployment_versioned(dep, None)
            .await
            .map(|_| ())
    }

    pub async fn upsert_deployment_versioned(
        &self,
        mut dep: ModelDeployment,
        expected_version: Option<u64>,
    ) -> Result<u64, AiError> {
        dep.id = dep.id.trim().to_string();
        dep.alias = dep.alias.trim().to_string();
        dep.upstream_model = dep.upstream_model.trim().to_string();
        validate_deployment(&dep)?;
        let current = {
            let state = self.state.lock().expect("admin plane");
            if !state
                .connections
                .contains_key(&(ConnectionScope::Deployment, dep.connection_id.clone()))
            {
                return Err(AiError::invalid_request("unknown connection"));
            }
            state.deployment_versions.get(&dep.id).copied()
        };
        check_expected_version(current, expected_version)?;
        #[cfg(feature = "postgres")]
        let next_version = if let Some(store) = &self.store {
            store.upsert_deployment(&dep, expected_version).await?
        } else {
            current.map(|version| version + 1).unwrap_or(1)
        };
        #[cfg(not(feature = "postgres"))]
        let next_version = current.map(|version| version + 1).unwrap_or(1);
        let rollback = Some(self.snapshot_state());
        {
            let mut state = self.state.lock().expect("admin plane");
            state.deployments.insert(dep.id.clone(), dep.clone());
            state
                .deployment_versions
                .insert(dep.id.clone(), next_version);
        }
        self.commit_live(rollback).await?;
        Ok(next_version)
    }

    pub fn deployment_version(&self, id: &str) -> Option<u64> {
        self.state
            .lock()
            .expect("admin plane")
            .deployment_versions
            .get(id)
            .copied()
    }

    pub async fn delete_deployment(&self, id: &str) -> Result<(), AiError> {
        self.delete_deployment_versioned(id, None).await
    }

    pub async fn delete_deployment_versioned(
        &self,
        id: &str,
        expected_version: Option<u64>,
    ) -> Result<(), AiError> {
        let policy_id = format!("deploy:{id}_rate");
        let remove_policy = {
            let state = self.state.lock().expect("admin plane");
            check_expected_version(state.deployment_versions.get(id).copied(), expected_version)?;
            if state
                .routes
                .iter()
                .any(|r| r.targets.iter().any(|t| t.deployment_id == id))
            {
                return Err(AiError::invalid_request(
                    "deployment still referenced by routes",
                ));
            }
            state.rate_limits.contains_key(&policy_id)
                && !state
                    .routes
                    .iter()
                    .any(|route| route.admission.as_deref() == Some(policy_id.as_str()))
        };
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.delete_deployment(id).await?;
            if remove_policy {
                store.delete_rate_limit_policy(&policy_id).await?;
            }
        }
        let rollback = Some(self.snapshot_state());
        {
            let mut state = self.state.lock().expect("admin plane");
            state.deployments.remove(id);
            state.deployment_versions.remove(id);
            if remove_policy {
                state.rate_limits.remove(&policy_id);
            }
        }
        self.commit_live(rollback).await?;
        Ok(())
    }
}
