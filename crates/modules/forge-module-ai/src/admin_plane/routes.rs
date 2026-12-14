use super::*;

impl AdminPlane {
    pub fn list_routes(&self) -> Vec<RouteDefinition> {
        self.state.lock().expect("admin plane").routes.clone()
    }

    pub async fn upsert_route(&self, route: RouteDefinition) -> Result<(), AiError> {
        if route.display_name.trim().is_empty() {
            return Err(AiError::invalid_request("display_name is required"));
        }
        {
            let state = self.state.lock().expect("admin plane");
            if let Some(policy) = &route.admission {
                if !state.rate_limits.contains_key(policy) {
                    return Err(AiError::invalid_request(format!(
                        "unknown admission policy `{policy}`"
                    )));
                }
            }
            if let Some(policy_id) = &route.budget_policy_id {
                let Some(policy) = state.budgets.get(policy_id) else {
                    return Err(AiError::invalid_request(format!(
                        "unknown budget policy `{policy_id}`"
                    )));
                };
                if policy
                    .scope
                    .tenant_id
                    .as_deref()
                    .is_some_and(|t| route.tenant_id.as_deref() != Some(t))
                    || policy
                        .scope
                        .route
                        .as_deref()
                        .is_some_and(|r| r != route.key.as_str())
                {
                    return Err(AiError::invalid_request(format!(
                        "budget policy `{policy_id}` scope mismatch"
                    )));
                }
            }
            for target in &route.targets {
                let Some(deployment) = state.deployments.get(&target.deployment_id) else {
                    return Err(AiError::invalid_request(format!(
                        "unknown deployment `{}`",
                        target.deployment_id
                    )));
                };
                if deployment.operation != route.operation {
                    return Err(AiError::invalid_request(format!(
                        "deployment `{}` operation does not match route operation",
                        target.deployment_id
                    )));
                }
            }
            let mut seen_targets = std::collections::BTreeSet::new();
            for target in &route.targets {
                if !seen_targets.insert(target.deployment_id.as_str()) {
                    return Err(AiError::invalid_request(format!(
                        "duplicate deployment target `{}`",
                        target.deployment_id
                    )));
                }
            }
            if route.targets.is_empty() {
                return Err(AiError::invalid_request(
                    "route requires at least one target deployment",
                ));
            }
            if route.prompt_binding.is_some() && route.operation != OperationKind::Chat {
                return Err(AiError::invalid_request(
                    "prompt binding is only supported on chat routes",
                ));
            }
            if let Some(binding) = &route.prompt_binding {
                let Some(prompt) = state.prompts.get(&binding.prompt_key) else {
                    return Err(AiError::invalid_request(format!(
                        "unknown prompt `{}`",
                        binding.prompt_key
                    )));
                };
                let version_id = binding
                    .version
                    .as_deref()
                    .or(prompt.active_version.as_deref());
                let Some(version_id) = version_id else {
                    return Err(AiError::invalid_request(format!(
                        "prompt `{}` has no published version",
                        binding.prompt_key
                    )));
                };
                let published = prompt.versions.iter().any(|version| {
                    version.version_id == version_id && version.status == "published"
                });
                if !published {
                    return Err(AiError::invalid_request(format!(
                        "prompt `{}@{version_id}` is not published",
                        binding.prompt_key
                    )));
                }
            }
        }
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.upsert_route(&route, None).await?;
        }
        let rollback = Some(self.snapshot_state());
        {
            let mut state = self.state.lock().expect("admin plane");
            if let Some(idx) = state.routes.iter().position(|r| {
                r.key.as_str() == route.key.as_str() && r.tenant_id == route.tenant_id
            }) {
                state.routes[idx] = route;
            } else {
                state.routes.push(route);
            }
        }
        self.commit_live(rollback).await?;
        Ok(())
    }

    pub async fn delete_route(&self, key: &str, tenant_id: Option<&str>) -> Result<(), AiError> {
        let tenant = tenant_id.map(str::to_string);
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.delete_route(key, tenant_id).await?;
        }
        let rollback = Some(self.snapshot_state());
        self.state
            .lock()
            .expect("admin plane")
            .routes
            .retain(|r| !(r.key.as_str() == key && r.tenant_id == tenant));
        self.commit_live(rollback).await?;
        Ok(())
    }
}
