//! Admin control-plane used by HTTP handlers (and tests).
//!
//! Memory is the request-serving cache. With the `postgres` feature and a
//! [`ControlPlaneStore`], every mutation **persists first**, then updates memory,
//! then republishes the live [`SnapshotStore`] shared with the gateway. Persist
//! failure leaves memory untouched; republish failure after a durable write
//! re-hydrates from the store so Admin and gateway stay aligned.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use forge_model::{
    summarize_effective_routes, validate_base_url, AdmissionPolicyRecord, BudgetPolicyRecord,
    ControlPlaneCandidate, CredentialHealth, CredentialPool, ModelDeployment, ProviderConnection,
    ProviderCredential, RateLimitPolicy, RouteDefinition, SnapshotStore,
};
use forge_module_ai_api::{error_codes, AiError};
use forge_secret::{credential_vault_ref, SecretRef, SecretStore, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::admin_types::{AiInvocationView, AiUsageBucket, AiUsageSource};
use crate::day::now_unix_ms;

#[cfg(feature = "postgres")]
use crate::store::ControlPlaneStore;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CredentialView {
    pub id: String,
    pub connection_id: String,
    pub label: String,
    pub priority: i32,
    pub weight: u32,
    pub enabled: bool,
    pub secret_present: bool,
    pub health: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cooling_until_unix_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_rate_limit_reason: Option<String>,
    pub secret_ref: SecretRef,
}

fn credential_health(
    pool: Option<&Arc<CredentialPool>>,
    credential_id: &str,
) -> (String, Option<u64>, Option<String>) {
    let Some(pool) = pool else {
        return ("unknown".into(), None, None);
    };
    match pool.health(credential_id, now_unix_ms() as u64) {
        Some(CredentialHealth::Healthy) => ("healthy".into(), None, None),
        Some(CredentialHealth::Disabled) => ("disabled".into(), None, None),
        Some(CredentialHealth::Cooling { until_unix_ms }) => {
            ("cooling".into(), Some(until_unix_ms), None)
        }
        Some(CredentialHealth::Failed { code }) => ("failed".into(), None, Some(code)),
        None => ("unknown".into(), None, None),
    }
}

#[derive(Default, Clone)]
struct PlaneState {
    connections: BTreeMap<String, ProviderConnection>,
    credentials: BTreeMap<String, ProviderCredential>,
    deployments: BTreeMap<String, ModelDeployment>,
    routes: Vec<RouteDefinition>,
    rate_limits: BTreeMap<String, AdmissionPolicyRecord>,
    budgets: BTreeMap<String, BudgetPolicyRecord>,
    prompts: BTreeMap<String, PromptAdminRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptAdminRecord {
    pub key: String,
    pub owner: String,
    pub active_version: Option<String>,
    pub versions: Vec<PromptVersionView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptVersionView {
    pub version_id: String,
    pub status: String,
    pub content_hash: String,
    pub messages: Value,
}

#[derive(Clone)]
pub struct AdminPlane {
    state: Arc<Mutex<PlaneState>>,
    live: SnapshotStore,
    secrets: Arc<dyn SecretStore>,
    #[cfg(feature = "postgres")]
    store: Option<ControlPlaneStore>,
    credential_pool: Option<Arc<CredentialPool>>,
    prompts: Option<forge_model::SharedPromptStore>,
}

pub struct AdminPlaneOptions {
    pub live: SnapshotStore,
    pub secrets: Arc<dyn SecretStore>,
    #[cfg(feature = "postgres")]
    pub store: Option<ControlPlaneStore>,
    pub credential_pool: Option<Arc<CredentialPool>>,
    /// Live gateway prompt store; refreshed after publish when present.
    pub prompts: Option<forge_model::SharedPromptStore>,
}

impl AdminPlane {
    pub fn new(live: SnapshotStore, secrets: Arc<dyn SecretStore>) -> Self {
        Self::with_options(AdminPlaneOptions {
            live,
            secrets,
            #[cfg(feature = "postgres")]
            store: None,
            credential_pool: None,
            prompts: None,
        })
    }

    pub fn with_options(opts: AdminPlaneOptions) -> Self {
        Self {
            state: Arc::new(Mutex::new(PlaneState::default())),
            live: opts.live,
            secrets: opts.secrets,
            #[cfg(feature = "postgres")]
            store: opts.store,
            credential_pool: opts.credential_pool,
            prompts: opts.prompts,
        }
    }

    pub fn shared(live: SnapshotStore, secrets: Arc<dyn SecretStore>) -> Arc<Self> {
        Arc::new(Self::new(live, secrets))
    }

    pub fn shared_with_options(opts: AdminPlaneOptions) -> Arc<Self> {
        Arc::new(Self::with_options(opts))
    }

    pub fn live(&self) -> &SnapshotStore {
        &self.live
    }

    pub fn secrets(&self) -> Arc<dyn SecretStore> {
        Arc::clone(&self.secrets)
    }

    #[cfg(feature = "postgres")]
    pub fn store(&self) -> Option<&ControlPlaneStore> {
        self.store.as_ref()
    }

    pub fn republish(&self) -> Result<u64, AiError> {
        let candidate = self.candidate()?;
        let snap = self
            .live
            .build_and_publish(candidate)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        Ok(snap.version)
    }

    fn snapshot_state(&self) -> PlaneState {
        self.state.lock().expect("admin plane").clone()
    }

    /// Republish the live snapshot. On failure: hydrate from PG when durable,
    /// otherwise restore `rollback` so memory never stays ahead of the gateway.
    async fn commit_live(&self, rollback: Option<PlaneState>) -> Result<u64, AiError> {
        match self.republish() {
            Ok(version) => Ok(version),
            Err(err) => {
                #[cfg(feature = "postgres")]
                if self.store.is_some() {
                    if self.hydrate_from_store().await.is_err() {
                        if let Some(prior) = rollback {
                            *self.state.lock().expect("admin plane") = prior;
                        }
                    }
                    return Err(err);
                }
                if let Some(prior) = rollback {
                    *self.state.lock().expect("admin plane") = prior;
                }
                Err(err)
            }
        }
    }

    pub fn candidate(&self) -> Result<ControlPlaneCandidate, AiError> {
        let state = self.state.lock().expect("admin plane");
        let mut candidate = ControlPlaneCandidate {
            connections: state.connections.clone(),
            deployments: state.deployments.clone(),
            ..ControlPlaneCandidate::default()
        };
        for route in &state.routes {
            if let Some(tenant) = &route.tenant_id {
                candidate
                    .routes
                    .insert_tenant(tenant.clone(), route.clone());
            } else {
                candidate.routes.insert_global(route.clone());
            }
        }
        for (key, prompt) in &state.prompts {
            candidate.prompts.by_key.insert(
                key.clone(),
                forge_model::PromptRecord {
                    key: key.clone(),
                    active_version: prompt.active_version.clone(),
                },
            );
        }
        candidate.admission_policies.by_id = state.rate_limits.clone();
        candidate.budget_policies.by_id = state.budgets.clone();
        Ok(candidate)
    }

    /// Replace in-memory state from a published candidate + credentials.
    pub fn replace_state(
        &self,
        candidate: ControlPlaneCandidate,
        credentials: Vec<ProviderCredential>,
        prompts: BTreeMap<String, PromptAdminRecord>,
    ) -> Result<u64, AiError> {
        for conn in candidate.connections.values() {
            validate_base_url(&conn.base_url, false)?;
        }
        {
            let mut state = self.state.lock().expect("admin plane");
            state.connections = candidate.connections.clone();
            state.deployments = candidate.deployments.clone();
            state.routes = candidate.routes.all().cloned().collect();
            state.rate_limits = candidate.admission_policies.by_id.clone();
            state.budgets = candidate.budget_policies.by_id.clone();
            state.prompts = prompts;
            state.credentials = credentials.into_iter().map(|c| (c.id.clone(), c)).collect();
        }
        if let Some(pool) = &self.credential_pool {
            for cred in self.credentials_for_pool() {
                pool.upsert(cred)?;
            }
        }
        self.republish()
    }

    #[cfg(feature = "postgres")]
    pub async fn hydrate_from_store(&self) -> Result<u64, AiError> {
        let Some(store) = &self.store else {
            return self.republish();
        };
        let candidate = store.load_candidate().await?;
        let credentials = store.load_credentials().await?;
        let prompts = store.load_prompt_admin().await?;
        self.replace_state(candidate, credentials, prompts)
    }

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
                state.connections.len(),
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
            #[cfg(feature = "postgres")]
            {
                Some(if let Some(store) = &self.store {
                    store.list_budget_windows().await?
                } else {
                    Vec::new()
                })
            }
            #[cfg(not(feature = "postgres"))]
            {
                Some(Vec::new())
            }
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

    pub fn list_connections(&self) -> Vec<ProviderConnection> {
        self.state
            .lock()
            .expect("admin plane")
            .connections
            .values()
            .cloned()
            .collect()
    }

    pub async fn upsert_connection(&self, conn: ProviderConnection) -> Result<(), AiError> {
        validate_base_url(&conn.base_url, false)?;
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.upsert_connection(&conn, None).await?;
        }
        let rollback = Some(self.snapshot_state());
        self.state
            .lock()
            .expect("admin plane")
            .connections
            .insert(conn.id.clone(), conn);
        self.commit_live(rollback).await?;
        Ok(())
    }

    pub async fn delete_connection(&self, id: &str) -> Result<(), AiError> {
        let removed: Vec<(String, SecretRef)> = {
            let state = self.state.lock().expect("admin plane");
            if state.deployments.values().any(|d| d.connection_id == id) {
                return Err(AiError::invalid_request(
                    "connection still referenced by deployments",
                ));
            }
            state
                .credentials
                .values()
                .filter(|c| c.connection_id == id)
                .map(|c| (c.id.clone(), c.secret_ref.clone()))
                .collect()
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
        }
        let rollback = Some(self.snapshot_state());
        {
            let mut state = self.state.lock().expect("admin plane");
            state.credentials.retain(|_, c| c.connection_id != id);
            state.connections.remove(id);
        }
        self.commit_live(rollback).await?;
        if let Some(pool) = &self.credential_pool {
            for (cid, _) in &removed {
                pool.remove(cid);
            }
        }
        Ok(())
    }

    pub async fn list_credentials(
        &self,
        connection_id: &str,
    ) -> Result<Vec<CredentialView>, AiError> {
        let creds: Vec<ProviderCredential> = self
            .state
            .lock()
            .expect("admin plane")
            .credentials
            .values()
            .filter(|c| c.connection_id == connection_id)
            .cloned()
            .collect();
        let mut out = Vec::with_capacity(creds.len());
        for c in creds {
            let secret_present = self.secrets.resolve(&c.secret_ref).await.is_ok();
            let (health, cooling_until_unix_ms, last_rate_limit_reason) =
                credential_health(self.credential_pool.as_ref(), &c.id);
            out.push(CredentialView {
                id: c.id,
                connection_id: c.connection_id,
                label: c.label,
                priority: c.priority,
                weight: c.weight,
                enabled: c.enabled,
                secret_present,
                health,
                cooling_until_unix_ms,
                last_rate_limit_reason,
                secret_ref: c.secret_ref,
            });
        }
        Ok(out)
    }

    pub async fn upsert_credential(
        &self,
        mut cred: ProviderCredential,
        secret_value: Option<String>,
    ) -> Result<CredentialView, AiError> {
        // Server-side vault path only — never accept a client-supplied secret_ref.
        cred.secret_ref = credential_vault_ref(&cred.id);
        {
            let state = self.state.lock().expect("admin plane");
            if state.credentials.values().any(|c| {
                c.connection_id == cred.connection_id && c.label == cred.label && c.id != cred.id
            }) {
                return Err(AiError::invalid_request(format!(
                    "duplicate credential label `{}`",
                    cred.label
                )));
            }
            if !state.connections.contains_key(&cred.connection_id) {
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
                if let Some(store) = &self.store {
                    let _ = store.delete_credential(&cred.id).await;
                }
                return Err(AiError::new(
                    error_codes::AI_CREDENTIAL_MISSING,
                    format!("secret write failed: {e}"),
                ));
            }
        }
        let secret_present = self.secrets.resolve(&cred.secret_ref).await.is_ok();
        if let Some(pool) = &self.credential_pool {
            pool.upsert(cred.clone())?;
        }
        let (health, cooling_until_unix_ms, last_rate_limit_reason) =
            credential_health(self.credential_pool.as_ref(), &cred.id);
        let view = CredentialView {
            id: cred.id.clone(),
            connection_id: cred.connection_id.clone(),
            label: cred.label.clone(),
            priority: cred.priority,
            weight: cred.weight,
            enabled: cred.enabled,
            secret_present,
            health,
            cooling_until_unix_ms,
            last_rate_limit_reason,
            secret_ref: cred.secret_ref.clone(),
        };
        self.state
            .lock()
            .expect("admin plane")
            .credentials
            .insert(cred.id.clone(), cred);
        Ok(view)
    }

    pub async fn delete_credential(
        &self,
        connection_id: &str,
        credential_id: &str,
    ) -> Result<(), AiError> {
        let secret_ref = {
            let state = self.state.lock().expect("admin plane");
            match state.credentials.get(credential_id) {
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
            .remove(credential_id);
        if let Some(pool) = &self.credential_pool {
            pool.remove(credential_id);
        }
        Ok(())
    }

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
        {
            let state = self.state.lock().expect("admin plane");
            if !state.connections.contains_key(&dep.connection_id) {
                return Err(AiError::invalid_request("unknown connection"));
            }
        }
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.upsert_deployment(&dep, None).await?;
        }
        let rollback = Some(self.snapshot_state());
        self.state
            .lock()
            .expect("admin plane")
            .deployments
            .insert(dep.id.clone(), dep);
        self.commit_live(rollback).await?;
        Ok(())
    }

    pub async fn delete_deployment(&self, id: &str) -> Result<(), AiError> {
        {
            let state = self.state.lock().expect("admin plane");
            if state
                .routes
                .iter()
                .any(|r| r.targets.iter().any(|t| t.deployment_id == id))
            {
                return Err(AiError::invalid_request(
                    "deployment still referenced by routes",
                ));
            }
        }
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.delete_deployment(id).await?;
        }
        let rollback = Some(self.snapshot_state());
        self.state
            .lock()
            .expect("admin plane")
            .deployments
            .remove(id);
        self.commit_live(rollback).await?;
        Ok(())
    }

    pub fn list_routes(&self) -> Vec<RouteDefinition> {
        self.state.lock().expect("admin plane").routes.clone()
    }

    pub async fn upsert_route(&self, route: RouteDefinition) -> Result<(), AiError> {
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
                    .tenant_id
                    .as_deref()
                    .is_some_and(|t| route.tenant_id.as_deref() != Some(t))
                    || policy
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
                if !state.deployments.contains_key(&target.deployment_id) {
                    return Err(AiError::invalid_request(format!(
                        "unknown deployment `{}`",
                        target.deployment_id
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

    pub fn list_rate_limits(&self) -> Vec<AdmissionPolicyRecord> {
        self.state
            .lock()
            .expect("admin plane")
            .rate_limits
            .values()
            .cloned()
            .collect()
    }

    pub async fn upsert_rate_limit(
        &self,
        id: String,
        policy: RateLimitPolicy,
        expected_version: Option<u64>,
    ) -> Result<AdmissionPolicyRecord, AiError> {
        let record = {
            let state = self.state.lock().expect("admin plane");
            let next_version = match (state.rate_limits.get(&id), expected_version) {
                (None, _) => 1,
                (Some(existing), Some(v)) if existing.version == v => v + 1,
                (Some(_), Some(_)) => {
                    return Err(AiError::new(
                        error_codes::AI_VERSION_CONFLICT,
                        "optimistic version conflict",
                    ));
                }
                (Some(existing), None) => existing.version + 1,
            };
            AdmissionPolicyRecord {
                id: id.clone(),
                version: next_version,
                policy: policy.clone(),
            }
        };
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store
                .upsert_rate_limit_policy(&id, &policy, expected_version)
                .await?;
        }
        let rollback = Some(self.snapshot_state());
        self.state
            .lock()
            .expect("admin plane")
            .rate_limits
            .insert(id, record.clone());
        self.commit_live(rollback).await?;
        Ok(record)
    }

    pub async fn delete_rate_limit(&self, id: &str) -> Result<(), AiError> {
        {
            let state = self.state.lock().expect("admin plane");
            if state
                .routes
                .iter()
                .any(|r| r.admission.as_deref() == Some(id))
            {
                return Err(AiError::invalid_request(
                    "rate-limit policy still referenced by routes",
                ));
            }
            if !state.rate_limits.contains_key(id) {
                return Err(AiError::invalid_request("rate-limit policy not found"));
            }
        }
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.delete_rate_limit_policy(id).await?;
        }
        let rollback = Some(self.snapshot_state());
        self.state
            .lock()
            .expect("admin plane")
            .rate_limits
            .remove(id);
        self.commit_live(rollback).await?;
        Ok(())
    }

    pub fn list_budgets(&self) -> Vec<BudgetPolicyRecord> {
        self.state
            .lock()
            .expect("admin plane")
            .budgets
            .values()
            .cloned()
            .collect()
    }

    pub async fn upsert_budget(
        &self,
        record: BudgetPolicyRecord,
        expected_version: Option<u64>,
    ) -> Result<BudgetPolicyRecord, AiError> {
        let next = {
            let state = self.state.lock().expect("admin plane");
            let next_version = match (state.budgets.get(&record.id), expected_version) {
                (None, _) => 1,
                (Some(existing), Some(v)) if existing.version == v => v + 1,
                (Some(_), Some(_)) => {
                    return Err(AiError::invalid_request("optimistic version conflict"));
                }
                (Some(existing), None) => existing.version + 1,
            };
            let mut next = record;
            next.version = next_version;
            next
        };
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.upsert_budget_policy(&next, expected_version).await?;
        }
        let rollback = Some(self.snapshot_state());
        self.state
            .lock()
            .expect("admin plane")
            .budgets
            .insert(next.id.clone(), next.clone());
        self.commit_live(rollback).await?;
        Ok(next)
    }

    pub async fn delete_budget(&self, id: &str) -> Result<(), AiError> {
        {
            let state = self.state.lock().expect("admin plane");
            if !state.budgets.contains_key(id) {
                return Err(AiError::invalid_request("budget policy not found"));
            }
        }
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.delete_budget_policy(id).await?;
        }
        let rollback = Some(self.snapshot_state());
        self.state.lock().expect("admin plane").budgets.remove(id);
        self.commit_live(rollback).await?;
        Ok(())
    }

    pub fn list_prompts(&self) -> Vec<PromptAdminRecord> {
        self.state
            .lock()
            .expect("admin plane")
            .prompts
            .values()
            .cloned()
            .collect()
    }

    pub async fn upsert_prompt(&self, prompt: PromptAdminRecord) -> Result<(), AiError> {
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            for version in &prompt.versions {
                if version.status == "draft" {
                    store
                        .insert_prompt_version(
                            &prompt.key,
                            &prompt.owner,
                            &version.version_id,
                            &version.status,
                            version.messages.clone(),
                            &version.content_hash,
                            "admin",
                        )
                        .await?;
                }
            }
        }
        let rollback = Some(self.snapshot_state());
        self.state
            .lock()
            .expect("admin plane")
            .prompts
            .insert(prompt.key.clone(), prompt);
        self.commit_live(rollback).await?;
        Ok(())
    }

    pub async fn publish_prompt_version(&self, key: &str, version_id: &str) -> Result<(), AiError> {
        {
            let state = self.state.lock().expect("admin plane");
            let prompt = state
                .prompts
                .get(key)
                .ok_or_else(|| AiError::invalid_request("prompt not found"))?;
            let version = prompt
                .versions
                .iter()
                .find(|v| v.version_id == version_id)
                .ok_or_else(|| AiError::invalid_request("prompt version not found"))?;
            if version.status != "draft" {
                return Err(AiError::invalid_request("only draft versions can publish"));
            }
        }
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.publish_prompt_version(key, version_id).await?;
        }
        let rollback = Some(self.snapshot_state());
        {
            let mut state = self.state.lock().expect("admin plane");
            let prompt = state
                .prompts
                .get_mut(key)
                .ok_or_else(|| AiError::invalid_request("prompt not found"))?;
            let version = prompt
                .versions
                .iter_mut()
                .find(|v| v.version_id == version_id)
                .ok_or_else(|| AiError::invalid_request("prompt version not found"))?;
            version.status = "published".into();
            prompt.active_version = Some(version_id.into());
        }
        self.commit_live(rollback).await?;
        self.refresh_prompt_store().await?;
        Ok(())
    }

    async fn refresh_prompt_store(&self) -> Result<(), AiError> {
        let Some(shared) = &self.prompts else {
            return Ok(());
        };
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            let loaded = store.load_prompt_store().await?;
            let mut guard = shared.write().map_err(|_| {
                AiError::new(
                    forge_module_ai_api::error_codes::AI_PROMPT_VALIDATION_FAILED,
                    "prompt store lock poisoned",
                )
            })?;
            *guard = loaded;
        }
        #[cfg(not(feature = "postgres"))]
        let _ = shared;
        Ok(())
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
        from_unix_ms: Option<i64>,
        to_unix_ms: Option<i64>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<AiInvocationView>, u64), AiError> {
        let Some(store) = &self.store else {
            return Ok((Vec::new(), 0));
        };
        store
            .list_invocations(
                route,
                tenant_id,
                status,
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
    ) -> Result<(Vec<AiUsageBucket>, AiUsageSource), AiError> {
        let Some(store) = &self.store else {
            return Ok((Vec::new(), AiUsageSource::Invocation));
        };
        store
            .list_usage(route, tenant_id, group_by, from_day, to_day)
            .await
    }
}
