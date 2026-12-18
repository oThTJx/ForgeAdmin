use super::*;

impl AdminPlane {
    pub async fn overview(
        &self,
        include_budget: bool,
        include_usage: bool,
    ) -> Result<crate::overview::AiOverviewResponse, AiError> {
        let (
            version,
            connections,
            credentials,
            deployments,
            routes,
            prompts,
            rate_limits,
            budgets,
            effective_routes,
        ) = {
            let state = self.state.lock().expect("admin plane");
            let snap = self.live.live();
            let version = snap.version;
            let effective_routes = summarize_effective_routes(&snap);
            (
                version,
                state
                    .connections
                    .keys()
                    .filter(|(scope, _)| *scope == ConnectionScope::Deployment)
                    .count(),
                state.credentials.len(),
                state.deployments.len(),
                state.routes.len(),
                state.prompts.len(),
                state.rate_limits.len(),
                state.budgets.len(),
                effective_routes,
            )
        };
        let ready_routes = effective_routes
            .iter()
            .filter(|row| row.status == forge_model::EffectiveRouteStatus::Ready)
            .count();
        let blocked_routes = effective_routes.len().saturating_sub(ready_routes);

        let budget_windows = if include_budget {
            Some(self.budget_status()?)
        } else {
            None
        };

        let cost_windows = if include_usage {
            #[cfg(feature = "postgres")]
            {
                if let Some(store) = &self.store {
                    Some(store.cost_windows().await?)
                } else {
                    None
                }
            }
            #[cfg(not(feature = "postgres"))]
            {
                None
            }
        } else {
            None
        };

        Ok(crate::overview::AiOverviewResponse {
            control_plane_version: version,
            connections,
            credentials,
            deployments,
            routes,
            prompts,
            rate_limit_policies: rate_limits,
            budget_policies: budgets,
            effective_routes,
            effective_ready: ready_routes,
            effective_blocked: blocked_routes,
            budget_windows,
            cost_windows,
        })
    }

    pub fn credentials_for_pool(&self) -> Vec<ProviderCredential> {
        self.state
            .lock()
            .expect("admin plane")
            .credentials
            .values()
            .cloned()
            .collect()
    }

    #[cfg(feature = "postgres")]
    pub async fn list_invocations(
        &self,
        route: Option<&str>,
        tenant_id: Option<&str>,
        status: Option<&str>,
        operation: Option<&str>,
        from_unix_ms: Option<i64>,
        to_unix_ms: Option<i64>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<Value>, i64), AiError> {
        let Some(store) = &self.store else {
            return Ok((Vec::new(), 0));
        };
        store
            .list_invocations(
                route,
                tenant_id,
                status,
                operation,
                from_unix_ms,
                to_unix_ms,
                limit,
                offset,
            )
            .await
    }

    #[cfg(feature = "postgres")]
    pub async fn list_usage(
        &self,
        route: Option<&str>,
        tenant_id: Option<&str>,
        group_by: &str,
        from_day: Option<&str>,
        to_day: Option<&str>,
    ) -> Result<(Vec<Value>, &'static str), AiError> {
        let Some(store) = &self.store else {
            return Ok((Vec::new(), "invocation"));
        };
        store
            .list_usage(route, tenant_id, group_by, from_day, to_day)
            .await
    }
}
