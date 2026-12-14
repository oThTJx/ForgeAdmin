//! Admin control-plane used by HTTP handlers (and tests).
//!
//! Memory is the request-serving cache. With the `postgres` feature and a
//! [`ControlPlaneStore`], every mutation **persists first**, then updates memory,
//! then republishes the live [`SnapshotStore`] shared with the gateway. Persist
//! failure leaves memory untouched; republish failure after a durable write
//! re-hydrates from the store so Admin and gateway stay aligned.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use forge_budget::{
    compute_status, validate_policy, BudgetAlertRecord, BudgetLedger, BudgetPolicyError,
    BudgetPolicyRecord, BudgetStatusView,
};
use forge_model::{
    prompt_content_hash, summarize_effective_routes, validate_base_url, validate_prompt_draft,
    validate_prompt_variables, AdmissionPolicyRecord, AuthScheme, ControlPlaneCandidate,
    CredentialPool, ModelDeployment, ParameterOverrides, PresetRegistry, PromptMessageTemplate,
    PromptVariable, ProviderConnection, ProviderCredential, RateLimitPolicy, RouteDefinition,
    SnapshotStore,
};
use forge_model_providers::{
    list_openai_compatible_models, DiscoveredModel, EgressPolicy, GuardedHttpClient,
};
use forge_module_ai_api::{error_codes, AiError, BillingComponent, BillingScheme, OperationKind};
use forge_secret::{credential_vault_ref, SecretRef, SecretStore, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    pub secret_ref: SecretRef,
    pub health: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cooling_until_unix_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_rate_limit_reason: Option<String>,
}

#[derive(Default, Clone)]
struct PlaneState {
    connections: BTreeMap<String, ProviderConnection>,
    connection_versions: BTreeMap<String, u64>,
    credentials: BTreeMap<String, ProviderCredential>,
    deployments: BTreeMap<String, ModelDeployment>,
    deployment_versions: BTreeMap<String, u64>,
    routes: Vec<RouteDefinition>,
    rate_limits: BTreeMap<String, AdmissionPolicyRecord>,
    budgets: BTreeMap<String, BudgetPolicyRecord>,
    prompts: BTreeMap<String, PromptAdminRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptAdminRecord {
    pub key: String,
    /// Operator-facing title. Key remains the durable id.
    pub display_name: String,
    pub active_version: Option<String>,
    #[serde(default)]
    pub variables: Vec<PromptVariable>,
    pub versions: Vec<PromptVersionView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptVersionView {
    pub version_id: String,
    pub status: String,
    pub content_hash: String,
    pub messages: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscoverModelsResult {
    pub connection_id: String,
    pub credential_id: String,
    pub auth: String,
    pub models: Vec<DiscoveredModelView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredModelView {
    pub id: String,
}

impl From<DiscoveredModel> for DiscoveredModelView {
    fn from(value: DiscoveredModel) -> Self {
        Self { id: value.id }
    }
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
    budget: Option<Arc<dyn BudgetLedger>>,
    http: Arc<GuardedHttpClient>,
}

pub struct AdminPlaneOptions {
    pub live: SnapshotStore,
    pub secrets: Arc<dyn SecretStore>,
    #[cfg(feature = "postgres")]
    pub store: Option<ControlPlaneStore>,
    pub credential_pool: Option<Arc<CredentialPool>>,
    /// Live gateway prompt store; refreshed after publish when present.
    pub prompts: Option<forge_model::SharedPromptStore>,
    /// Reservation ledger shared with the gateway; powers status/alerts.
    pub budget: Option<Arc<dyn BudgetLedger>>,
    /// When set, overrides the default public-egress HTTP client (tests).
    pub http: Option<Arc<GuardedHttpClient>>,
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
            budget: None,
            http: None,
        })
    }

    pub fn with_options(opts: AdminPlaneOptions) -> Self {
        let http =
            opts.http.unwrap_or_else(|| {
                Arc::new(GuardedHttpClient::new(EgressPolicy::default()).expect(
                    "egress HTTP client must initialize; refusing to fall back to test policy",
                ))
            });
        Self {
            state: Arc::new(Mutex::new(PlaneState::default())),
            live: opts.live,
            secrets: opts.secrets,
            #[cfg(feature = "postgres")]
            store: opts.store,
            credential_pool: opts.credential_pool,
            prompts: opts.prompts,
            budget: opts.budget,
            http,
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
        self.replace_state_with_versions(
            candidate,
            credentials,
            prompts,
            BTreeMap::new(),
            BTreeMap::new(),
        )
    }

    fn replace_state_with_versions(
        &self,
        candidate: ControlPlaneCandidate,
        credentials: Vec<ProviderCredential>,
        prompts: BTreeMap<String, PromptAdminRecord>,
        connection_versions: BTreeMap<String, u64>,
        deployment_versions: BTreeMap<String, u64>,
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
            state.connection_versions = state
                .connections
                .keys()
                .map(|id| {
                    (
                        id.clone(),
                        connection_versions.get(id).copied().unwrap_or(1),
                    )
                })
                .collect();
            state.deployment_versions = state
                .deployments
                .keys()
                .map(|id| {
                    (
                        id.clone(),
                        deployment_versions.get(id).copied().unwrap_or(1),
                    )
                })
                .collect();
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
        let (connection_versions, deployment_versions) = store.load_resource_versions().await?;
        self.replace_state_with_versions(
            candidate,
            credentials,
            prompts,
            connection_versions,
            deployment_versions,
        )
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

    fn credential_health(&self, id: &str) -> (String, Option<u64>, Option<String>) {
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
            if state.credentials.values().any(|c| {
                c.connection_id == cred.connection_id
                    && c.label.eq_ignore_ascii_case(&cred.label)
                    && c.id != cred.id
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
        if let Some(pool) = &self.credential_pool {
            pool.upsert(cred.clone())?;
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
            if !state.connections.contains_key(&dep.connection_id) {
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

    pub fn get_budget(&self, id: &str) -> Option<BudgetPolicyRecord> {
        self.state
            .lock()
            .expect("admin plane")
            .budgets
            .get(id)
            .cloned()
    }

    pub async fn upsert_budget(
        &self,
        mut record: BudgetPolicyRecord,
        expected_version: Option<u64>,
    ) -> Result<BudgetPolicyRecord, AiError> {
        record.id = record.id.trim().to_string();
        record.name = record.name.trim().to_string();
        validate_public_id("budget", &record.id, 128)?;
        validate_policy(&record).map_err(map_policy_err)?;

        let now = now_unix_ms();
        let next = {
            let state = self.state.lock().expect("admin plane");
            let existing = state.budgets.get(&record.id).cloned();
            match (existing.as_ref(), expected_version) {
                (Some(current), Some(expected)) if current.version != expected => {
                    return Err(AiError::new(
                        error_codes::AI_VERSION_CONFLICT,
                        "optimistic version conflict",
                    ));
                }
                (None, Some(_)) => {
                    return Err(AiError::invalid_request("budget policy not found"));
                }
                _ => {}
            }
            for other in state.budgets.values() {
                if other.id == record.id {
                    continue;
                }
                if other.name.eq_ignore_ascii_case(&record.name) {
                    return Err(AiError::invalid_request(format!(
                        "budget name `{}` is already in use",
                        record.name
                    )));
                }
                if other.scope == record.scope && other.budget_window == record.budget_window {
                    return Err(AiError::invalid_request(
                        "a budget policy already exists for this scope and window",
                    ));
                }
            }
            let mut next = record;
            next.version = existing
                .as_ref()
                .map(|current| current.version + 1)
                .unwrap_or(1);
            next.created_at_unix_ms = existing
                .as_ref()
                .map(|current| current.created_at_unix_ms)
                .unwrap_or(now);
            next.updated_at_unix_ms = now;
            next
        };

        #[cfg(feature = "postgres")]
        let next = if let Some(store) = &self.store {
            let version = store.upsert_budget_policy(&next, expected_version).await?;
            let mut persisted = next;
            persisted.version = version;
            persisted
        } else {
            next
        };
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
            if state
                .routes
                .iter()
                .any(|route| route.budget_policy_id.as_deref() == Some(id))
            {
                return Err(AiError::invalid_request(
                    "budget policy is bound to routes; unbind before deleting",
                ));
            }
        }
        if let Some(ledger) = &self.budget {
            if ledger
                .active_reservation_count(id)
                .map_err(map_ledger_err)?
                > 0
            {
                return Err(AiError::invalid_request(
                    "budget policy has active reservations",
                ));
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

    /// Spend/reservation pressure for every policy at the current instant.
    pub fn budget_status(&self) -> Result<Vec<BudgetStatusView>, AiError> {
        let policies: Vec<BudgetPolicyRecord> = {
            let state = self.state.lock().expect("admin plane");
            state.budgets.values().cloned().collect()
        };
        let now = now_unix_ms();
        let mut rows = Vec::with_capacity(policies.len());
        for policy in policies {
            let status = match &self.budget {
                Some(ledger) => ledger.snapshot(&policy, now).map_err(map_ledger_err)?,
                None => compute_status(&policy, 0, 0, now),
            };
            rows.push(status);
        }
        rows.sort_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then_with(|| left.policy_id.cmp(&right.policy_id))
        });
        Ok(rows)
    }

    pub fn budget_alerts(&self, limit: usize) -> Result<Vec<BudgetAlertRecord>, AiError> {
        match &self.budget {
            Some(ledger) => ledger.alerts(limit).map_err(map_ledger_err),
            None => Ok(Vec::new()),
        }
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
        let display_name = prompt.display_name.trim().to_string();
        if display_name.is_empty() {
            return Err(AiError::invalid_request("display_name is required"));
        }
        validate_prompt_key(&prompt.key)?;
        validate_prompt_variables(&prompt.variables)?;
        if prompt.versions.is_empty() {
            return Err(AiError::invalid_request(
                "prompt requires at least one version",
            ));
        }
        let existing = {
            self.state
                .lock()
                .expect("admin plane")
                .prompts
                .get(&prompt.key)
                .cloned()
        };

        let mut seen = std::collections::BTreeSet::new();
        let mut drafts: Vec<(String, Value, String)> = Vec::new();
        let mut versions_out: Vec<PromptVersionView> = Vec::new();
        for version in &prompt.versions {
            validate_prompt_version_id(&version.version_id)?;
            if !seen.insert(version.version_id.clone()) {
                return Err(AiError::invalid_request(format!(
                    "duplicate prompt version `{}`",
                    version.version_id
                )));
            }
            if version.status != "draft" {
                let Some(stored) = existing.as_ref().and_then(|p| {
                    p.versions
                        .iter()
                        .find(|v| v.version_id == version.version_id)
                }) else {
                    return Err(AiError::invalid_request(format!(
                        "prompt version `{}` is introduced by publish, not upsert",
                        version.version_id
                    )));
                };
                if stored.status != version.status {
                    return Err(AiError::invalid_request(format!(
                        "prompt version `{}` status changes through publish",
                        version.version_id
                    )));
                }
                versions_out.push(stored.clone());
                continue;
            }
            if let Some(stored) = existing.as_ref().and_then(|p| {
                p.versions
                    .iter()
                    .find(|v| v.version_id == version.version_id)
            }) {
                if stored.status != "draft" {
                    return Err(AiError::invalid_request(format!(
                        "prompt version `{}` is immutable after publish",
                        version.version_id
                    )));
                }
            }
            let messages: Vec<PromptMessageTemplate> =
                serde_json::from_value(version.messages.clone()).map_err(|e| {
                    AiError::invalid_request(format!(
                        "prompt version `{}` messages: {e}",
                        version.version_id
                    ))
                })?;
            validate_prompt_draft(&messages, &prompt.variables)?;
            let content_hash = prompt_content_hash(&messages, &[], None);
            let messages = serde_json::to_value(&messages)
                .map_err(|e| AiError::invalid_request(e.to_string()))?;
            versions_out.push(PromptVersionView {
                version_id: version.version_id.clone(),
                status: "draft".into(),
                content_hash: content_hash.clone(),
                messages: messages.clone(),
            });
            drafts.push((version.version_id.clone(), messages, content_hash));
        }
        // Versions omitted by a client are preserved: saving one draft never
        // deletes another version or a published history row.
        if let Some(existing) = &existing {
            for version in &existing.versions {
                if !seen.contains(&version.version_id) {
                    versions_out.push(version.clone());
                }
            }
        }
        let active_version = existing
            .as_ref()
            .and_then(|current| current.active_version.clone());

        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store
                .upsert_prompt_header(&prompt.key, &display_name, &prompt.variables)
                .await?;
            for (version_id, messages, content_hash) in &drafts {
                store
                    .upsert_prompt_draft(
                        &prompt.key,
                        version_id,
                        messages.clone(),
                        content_hash,
                        "admin",
                    )
                    .await?;
            }
        }
        let normalized = PromptAdminRecord {
            key: prompt.key,
            display_name,
            active_version,
            variables: prompt.variables,
            versions: versions_out,
        };
        let rollback = Some(self.snapshot_state());
        self.state
            .lock()
            .expect("admin plane")
            .prompts
            .insert(normalized.key.clone(), normalized);
        self.commit_live(rollback).await?;
        if !drafts.is_empty() {
            self.refresh_prompt_store().await?;
        }
        Ok(())
    }

    pub async fn publish_prompt_version(&self, key: &str, version_id: &str) -> Result<(), AiError> {
        let (messages, content_hash) = {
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
            let messages: Vec<PromptMessageTemplate> =
                serde_json::from_value(version.messages.clone())
                    .map_err(|e| AiError::invalid_request(format!("prompt messages: {e}")))?;
            validate_prompt_draft(&messages, &prompt.variables)?;
            let content_hash = prompt_content_hash(&messages, &[], None);
            (
                serde_json::to_value(&messages)
                    .map_err(|e| AiError::invalid_request(e.to_string()))?,
                content_hash,
            )
        };
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store
                .publish_prompt_version(key, version_id, &content_hash)
                .await?;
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
            version.content_hash = content_hash;
            version.messages = messages;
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

    pub async fn delete_prompt(&self, key: &str) -> Result<(), AiError> {
        {
            let state = self.state.lock().expect("admin plane");
            if !state.prompts.contains_key(key) {
                return Err(AiError::invalid_request("prompt not found"));
            }
            if state.routes.iter().any(|route| {
                route
                    .prompt_binding
                    .as_ref()
                    .is_some_and(|binding| binding.prompt_key == key)
            }) {
                return Err(AiError::invalid_request(
                    "prompt is still bound to a route; unbind it first",
                ));
            }
        }
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.delete_prompt(key).await?;
        }
        let rollback = Some(self.snapshot_state());
        self.state.lock().expect("admin plane").prompts.remove(key);
        self.commit_live(rollback).await?;
        self.refresh_prompt_store().await?;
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

fn now_unix_ms() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn check_expected_version(current: Option<u64>, expected: Option<u64>) -> Result<(), AiError> {
    match expected {
        None => Ok(()),
        Some(expected) if current == Some(expected) => Ok(()),
        Some(_) => Err(AiError::new(
            error_codes::AI_VERSION_CONFLICT,
            "optimistic version conflict",
        )),
    }
}

fn map_policy_err(err: BudgetPolicyError) -> AiError {
    AiError::new(error_codes::AI_INVALID_REQUEST, err.to_string())
}

fn map_ledger_err(err: forge_budget::BudgetLedgerError) -> AiError {
    AiError::new(error_codes::AI_BUDGET_UNAVAILABLE, err.to_string())
}

/// Path-safe prompt key (`platform.assistant` style: lower-case, digits, `. _ -`).
fn validate_prompt_key(key: &str) -> Result<(), AiError> {
    validate_public_id("prompt", key, 128)
}

/// Lower-case public identifier used in URLs/ledgers (no slashes or spaces).
fn validate_public_id(kind: &str, value: &str, max_len: usize) -> Result<(), AiError> {
    let mut chars = value.chars();
    let valid = matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && value.len() <= max_len
        && chars.all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.' || c == '-'
        });
    if valid {
        Ok(())
    } else {
        Err(AiError::invalid_request(format!(
            "{kind} id must be 1-{max_len} lower-case letters, digits, `.`, `_` or `-`"
        )))
    }
}

fn validate_prompt_version_id(version_id: &str) -> Result<(), AiError> {
    validate_public_id("prompt version", version_id, 32)
}

const RESERVED_EXTRA_KEYS: &[&str] = &[
    "model",
    "messages",
    "input",
    "prompt",
    "stream",
    "tools",
    "response_format",
    "system",
    "temperature",
    "top_p",
    "seed",
    "stop",
    "max_tokens",
    "max_completion_tokens",
    "max_output_tokens",
    "reasoning",
    "reasoning_effort",
    "thinking",
    "enable_thinking",
    "authorization",
    "api_key",
    "x-api-key",
];

fn validate_deployment(dep: &ModelDeployment) -> Result<(), AiError> {
    validate_slug_id("deployment", &dep.id)?;
    if dep.alias.is_empty() {
        return Err(AiError::invalid_request("deployment alias is required"));
    }
    if dep.upstream_model.is_empty() {
        return Err(AiError::invalid_request("upstream model is required"));
    }
    if dep.endpoint.adapter_id.as_str().trim().is_empty() {
        return Err(AiError::invalid_request("adapter_id is required"));
    }
    let path = dep.endpoint.endpoint_path.trim();
    if !path.starts_with('/') || path.starts_with("//") || path.contains("://") {
        return Err(AiError::invalid_request(
            "endpoint_path must be a relative path starting with `/`",
        ));
    }
    validate_billing(dep.operation, &dep.billing)?;
    validate_overrides(&dep.default_params)
}

fn validate_slug_id(kind: &str, value: &str) -> Result<(), AiError> {
    let mut chars = value.chars();
    let valid = matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && value.len() <= 128
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if valid {
        Ok(())
    } else {
        Err(AiError::invalid_request(format!(
            "{kind} id must be 1-128 lower-case letters, digits, `_` or `-`"
        )))
    }
}

fn validate_price(field: &str, value: f64) -> Result<(), AiError> {
    if !value.is_finite() || value < 0.0 {
        return Err(AiError::invalid_request(format!(
            "billing `{field}` must be a finite non-negative number"
        )));
    }
    Ok(())
}

fn token_component(scheme: &BillingScheme) -> bool {
    match scheme {
        BillingScheme::Tokens { .. } => true,
        BillingScheme::Hybrid(parts) => parts
            .iter()
            .any(|part| matches!(part, BillingComponent::Tokens { .. })),
        _ => false,
    }
}

fn unit_component(scheme: &BillingScheme, wanted: fn(&BillingComponent) -> bool) -> bool {
    match scheme {
        BillingScheme::Hybrid(parts) => parts.iter().any(wanted),
        BillingScheme::PerImage { .. } => wanted(&BillingComponent::PerImage {
            price_per_image: 0.0,
        }),
        BillingScheme::PerSecond { .. } => wanted(&BillingComponent::PerSecond {
            price_per_second: 0.0,
        }),
        BillingScheme::PerCharacter { .. } => wanted(&BillingComponent::PerCharacter {
            price_per_character: 0.0,
        }),
        BillingScheme::Tokens { .. } => wanted(&BillingComponent::Tokens {
            input_per_million: 0.0,
            output_per_million: 0.0,
        }),
    }
}

fn validate_billing(operation: OperationKind, scheme: &BillingScheme) -> Result<(), AiError> {
    match scheme {
        BillingScheme::Tokens {
            input_per_million,
            output_per_million,
            cached_input_per_million,
        } => {
            validate_price("input_per_million", *input_per_million)?;
            validate_price("output_per_million", *output_per_million)?;
            if let Some(value) = cached_input_per_million {
                validate_price("cached_input_per_million", *value)?;
            }
        }
        BillingScheme::PerImage { price_per_image } => {
            validate_price("price_per_image", *price_per_image)?;
        }
        BillingScheme::PerSecond { price_per_second } => {
            validate_price("price_per_second", *price_per_second)?;
        }
        BillingScheme::PerCharacter {
            price_per_character,
        } => {
            validate_price("price_per_character", *price_per_character)?;
        }
        BillingScheme::Hybrid(parts) => {
            if parts.is_empty() {
                return Err(AiError::invalid_request(
                    "hybrid billing needs at least one component",
                ));
            }
            for part in parts {
                match part {
                    BillingComponent::Tokens {
                        input_per_million,
                        output_per_million,
                    } => {
                        validate_price("input_per_million", *input_per_million)?;
                        validate_price("output_per_million", *output_per_million)?;
                    }
                    BillingComponent::PerImage { price_per_image } => {
                        validate_price("price_per_image", *price_per_image)?;
                    }
                    BillingComponent::PerSecond { price_per_second } => {
                        validate_price("price_per_second", *price_per_second)?;
                    }
                    BillingComponent::PerCharacter {
                        price_per_character,
                    } => {
                        validate_price("price_per_character", *price_per_character)?;
                    }
                }
            }
        }
    }
    let compatible = match operation {
        OperationKind::Chat | OperationKind::Embedding | OperationKind::Rerank => {
            token_component(scheme)
        }
        OperationKind::Translation => {
            unit_component(scheme, |part| {
                matches!(part, BillingComponent::PerCharacter { .. })
            }) || token_component(scheme)
        }
        OperationKind::TextToSpeech => unit_component(scheme, |part| {
            matches!(part, BillingComponent::PerCharacter { .. })
        }),
        OperationKind::ImageGeneration | OperationKind::ImageEdit => {
            unit_component(scheme, |part| {
                matches!(part, BillingComponent::PerImage { .. })
            })
        }
        OperationKind::SpeechToText | OperationKind::VideoGeneration | OperationKind::Realtime => {
            unit_component(scheme, |part| {
                matches!(part, BillingComponent::PerSecond { .. })
            })
        }
    };
    if !compatible {
        return Err(AiError::invalid_request(format!(
            "billing scheme does not report the usage `{}` needs",
            operation.as_str()
        )));
    }
    Ok(())
}

fn validate_overrides(params: &ParameterOverrides) -> Result<(), AiError> {
    if let Some(value) = params.temperature {
        if !value.is_finite() || !(0.0..=2.0).contains(&value) {
            return Err(AiError::invalid_request(
                "temperature must be between 0 and 2",
            ));
        }
    }
    if let Some(value) = params.top_p {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(AiError::invalid_request("top_p must be between 0 and 1"));
        }
    }
    if params.max_output_tokens == Some(0) {
        return Err(AiError::invalid_request("max_output_tokens must be > 0"));
    }
    if params.stop.iter().any(|stop| stop.trim().is_empty()) {
        return Err(AiError::invalid_request("stop sequences must not be empty"));
    }
    if let Some(reasoning) = &params.reasoning {
        match reasoning {
            Value::String(effort) => {
                if !matches!(effort.as_str(), "low" | "medium" | "high") {
                    return Err(AiError::invalid_request(
                        "reasoning effort must be low, medium or high",
                    ));
                }
            }
            Value::Object(map) => {
                if let Some(enabled) = map.get("enabled") {
                    if !enabled.is_boolean() {
                        return Err(AiError::invalid_request(
                            "reasoning.enabled must be a boolean",
                        ));
                    }
                }
                if let Some(effort) = map.get("effort") {
                    if !matches!(effort.as_str(), Some("low" | "medium" | "high")) {
                        return Err(AiError::invalid_request(
                            "reasoning.effort must be low, medium or high",
                        ));
                    }
                }
                if let Some(budget) = map.get("budget_tokens") {
                    if budget.as_u64().is_none_or(|value| value == 0) {
                        return Err(AiError::invalid_request(
                            "reasoning.budget_tokens must be a positive integer",
                        ));
                    }
                }
            }
            _ => {
                return Err(AiError::invalid_request(
                    "reasoning must be an effort string or an object",
                ));
            }
        }
    }
    if let Some(Value::Object(extra)) = &params.extra {
        for key in extra.keys() {
            if RESERVED_EXTRA_KEYS.contains(&key.as_str()) {
                return Err(AiError::invalid_request(format!(
                    "extra key `{key}` is reserved"
                )));
            }
        }
    } else if params.extra.as_ref().is_some_and(|value| !value.is_null()) {
        return Err(AiError::invalid_request("extra must be a JSON object"));
    }
    Ok(())
}
