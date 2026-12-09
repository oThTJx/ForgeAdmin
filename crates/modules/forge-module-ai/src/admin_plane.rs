//! In-process admin control-plane used by HTTP handlers (and tests).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use forge_model::{
    AdmissionPolicyRecord, BudgetPolicyRecord, ControlPlaneCandidate, ModelDeployment,
    ProviderConnection, ProviderCredential, RateLimitPolicy, RouteDefinition, SnapshotStore,
};
use forge_module_ai_api::{error_codes, AiError};
use forge_secret::{SecretRef, SecretStore, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
}

#[derive(Default)]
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
}

impl AdminPlane {
    pub fn new(live: SnapshotStore, secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            state: Arc::new(Mutex::new(PlaneState::default())),
            live,
            secrets,
        }
    }

    pub fn shared(live: SnapshotStore, secrets: Arc<dyn SecretStore>) -> Arc<Self> {
        Arc::new(Self::new(live, secrets))
    }

    pub fn live(&self) -> &SnapshotStore {
        &self.live
    }

    pub fn secrets(&self) -> Arc<dyn SecretStore> {
        Arc::clone(&self.secrets)
    }

    pub fn republish(&self) -> Result<u64, AiError> {
        let candidate = self.candidate()?;
        let snap = self
            .live
            .build_and_publish(candidate)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        Ok(snap.version)
    }

    pub fn candidate(&self) -> Result<ControlPlaneCandidate, AiError> {
        let state = self.state.lock().expect("admin plane");
        let mut candidate = ControlPlaneCandidate::default();
        candidate.connections = state.connections.clone();
        candidate.deployments = state.deployments.clone();
        for route in &state.routes {
            if let Some(tenant) = &route.tenant_id {
                candidate.routes.insert_tenant(tenant.clone(), route.clone());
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

    pub fn overview(&self) -> Value {
        let state = self.state.lock().expect("admin plane");
        let version = self.live.live().version;
        serde_json::json!({
            "control_plane_version": version,
            "connections": state.connections.len(),
            "credentials": state.credentials.len(),
            "deployments": state.deployments.len(),
            "routes": state.routes.len(),
            "prompts": state.prompts.len(),
            "rate_limit_policies": state.rate_limits.len(),
            "budget_policies": state.budgets.len(),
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

    pub fn upsert_connection(&self, conn: ProviderConnection) -> Result<(), AiError> {
        self.state
            .lock()
            .expect("admin plane")
            .connections
            .insert(conn.id.clone(), conn);
        self.republish()?;
        Ok(())
    }

    pub fn delete_connection(&self, id: &str) -> Result<(), AiError> {
        let mut state = self.state.lock().expect("admin plane");
        if state.deployments.values().any(|d| d.connection_id == id) {
            return Err(AiError::invalid_request(
                "connection still referenced by deployments",
            ));
        }
        state.credentials.retain(|_, c| c.connection_id != id);
        state.connections.remove(id);
        drop(state);
        self.republish()?;
        Ok(())
    }

    pub fn list_credentials(&self, connection_id: &str) -> Vec<CredentialView> {
        self.state
            .lock()
            .expect("admin plane")
            .credentials
            .values()
            .filter(|c| c.connection_id == connection_id)
            .map(|c| CredentialView {
                id: c.id.clone(),
                connection_id: c.connection_id.clone(),
                label: c.label.clone(),
                priority: c.priority,
                weight: c.weight,
                enabled: c.enabled,
                secret_present: true,
                secret_ref: c.secret_ref.clone(),
            })
            .collect()
    }

    pub async fn upsert_credential(
        &self,
        cred: ProviderCredential,
        secret_value: Option<String>,
    ) -> Result<CredentialView, AiError> {
        {
            let state = self.state.lock().expect("admin plane");
            if state
                .credentials
                .values()
                .any(|c| {
                    c.connection_id == cred.connection_id
                        && c.label == cred.label
                        && c.id != cred.id
                })
            {
                return Err(AiError::invalid_request(format!(
                    "duplicate credential label `{}`",
                    cred.label
                )));
            }
            if !state.connections.contains_key(&cred.connection_id) {
                return Err(AiError::invalid_request("unknown connection"));
            }
        }
        if let Some(value) = secret_value {
            self.secrets
                .put(&cred.secret_ref, SecretString::new(value))
                .await
                .map_err(|e| {
                    AiError::new(
                        error_codes::AI_CREDENTIAL_MISSING,
                        format!("secret write failed: {e}"),
                    )
                })?;
        } else {
            // Presence check only — do not create empty secrets.
            let _ = self.secrets.resolve(&cred.secret_ref).await.map_err(|e| {
                AiError::new(
                    error_codes::AI_CREDENTIAL_MISSING,
                    format!("secret missing for credential `{}`: {e}", cred.id),
                )
            })?;
        }
        let view = CredentialView {
            id: cred.id.clone(),
            connection_id: cred.connection_id.clone(),
            label: cred.label.clone(),
            priority: cred.priority,
            weight: cred.weight,
            enabled: cred.enabled,
            secret_present: true,
            secret_ref: cred.secret_ref.clone(),
        };
        self.state
            .lock()
            .expect("admin plane")
            .credentials
            .insert(cred.id.clone(), cred);
        Ok(view)
    }

    pub fn delete_credential(&self, connection_id: &str, credential_id: &str) -> Result<(), AiError> {
        let mut state = self.state.lock().expect("admin plane");
        match state.credentials.get(credential_id) {
            Some(c) if c.connection_id == connection_id => {
                state.credentials.remove(credential_id);
                Ok(())
            }
            _ => Err(AiError::invalid_request("credential not found")),
        }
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

    pub fn upsert_deployment(&self, dep: ModelDeployment) -> Result<(), AiError> {
        let mut state = self.state.lock().expect("admin plane");
        if !state.connections.contains_key(&dep.connection_id) {
            return Err(AiError::invalid_request("unknown connection"));
        }
        state.deployments.insert(dep.id.clone(), dep);
        drop(state);
        self.republish()?;
        Ok(())
    }

    pub fn delete_deployment(&self, id: &str) -> Result<(), AiError> {
        self.state
            .lock()
            .expect("admin plane")
            .deployments
            .remove(id);
        self.republish()?;
        Ok(())
    }

    pub fn list_routes(&self) -> Vec<RouteDefinition> {
        self.state.lock().expect("admin plane").routes.clone()
    }

    pub fn upsert_route(&self, route: RouteDefinition) -> Result<(), AiError> {
        let mut state = self.state.lock().expect("admin plane");
        if let Some(idx) = state.routes.iter().position(|r| {
            r.key.as_str() == route.key.as_str() && r.tenant_id == route.tenant_id
        }) {
            state.routes[idx] = route;
        } else {
            state.routes.push(route);
        }
        drop(state);
        self.republish()?;
        Ok(())
    }

    pub fn delete_route(&self, key: &str, tenant_id: Option<&str>) -> Result<(), AiError> {
        let tenant = tenant_id.map(str::to_string);
        self.state
            .lock()
            .expect("admin plane")
            .routes
            .retain(|r| !(r.key.as_str() == key && r.tenant_id == tenant));
        self.republish()?;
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

    pub fn upsert_rate_limit(
        &self,
        id: String,
        policy: RateLimitPolicy,
        expected_version: Option<u64>,
    ) -> Result<AdmissionPolicyRecord, AiError> {
        let mut state = self.state.lock().expect("admin plane");
        let next_version = match (state.rate_limits.get(&id), expected_version) {
            (None, _) => 1,
            (Some(existing), Some(v)) if existing.version == v => v + 1,
            (Some(_), Some(_)) => {
                return Err(AiError::invalid_request("optimistic version conflict"));
            }
            (Some(existing), None) => existing.version + 1,
        };
        let record = AdmissionPolicyRecord {
            id: id.clone(),
            version: next_version,
            policy,
        };
        state.rate_limits.insert(id, record.clone());
        drop(state);
        self.republish()?;
        Ok(record)
    }

    pub fn delete_rate_limit(&self, id: &str) -> Result<(), AiError> {
        self.state
            .lock()
            .expect("admin plane")
            .rate_limits
            .remove(id);
        self.republish()?;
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

    pub fn upsert_budget(
        &self,
        record: BudgetPolicyRecord,
        expected_version: Option<u64>,
    ) -> Result<BudgetPolicyRecord, AiError> {
        let mut state = self.state.lock().expect("admin plane");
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
        state.budgets.insert(next.id.clone(), next.clone());
        drop(state);
        self.republish()?;
        Ok(next)
    }

    pub fn delete_budget(&self, id: &str) -> Result<(), AiError> {
        self.state.lock().expect("admin plane").budgets.remove(id);
        self.republish()?;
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

    pub fn upsert_prompt(&self, prompt: PromptAdminRecord) -> Result<(), AiError> {
        self.state
            .lock()
            .expect("admin plane")
            .prompts
            .insert(prompt.key.clone(), prompt);
        self.republish()?;
        Ok(())
    }

    pub fn publish_prompt_version(&self, key: &str, version_id: &str) -> Result<(), AiError> {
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
        if version.status != "draft" {
            return Err(AiError::invalid_request("only draft versions can publish"));
        }
        version.status = "published".into();
        prompt.active_version = Some(version_id.into());
        drop(state);
        self.republish()?;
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
}
