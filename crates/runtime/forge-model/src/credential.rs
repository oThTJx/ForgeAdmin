//! Multi-key credential pool with priority, weight, cooldown, and sticky selection.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use forge_module_ai_api::{error_codes, AiError};
use forge_secret::{SecretRef, SecretStore, SecretString};
use serde::{Deserialize, Serialize};

/// Short-lived credential material for one adapter call.
#[derive(Clone)]
pub struct CredentialLease {
    pub credential_id: String,
    pub secret: SecretString,
}

impl std::fmt::Debug for CredentialLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialLease")
            .field("credential_id", &self.credential_id)
            .field("secret", &self.secret)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct SelectedCredential {
    pub lease: CredentialLease,
    pub reason: SelectReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectReason {
    Sticky,
    Priority,
    WeightedRoundRobin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct CredentialLimits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrency: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderCredential {
    pub id: String,
    pub connection_id: String,
    pub label: String,
    pub secret_ref: SecretRef,
    pub priority: i32,
    pub weight: u32,
    pub enabled: bool,
    #[serde(default)]
    pub limits: CredentialLimits,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialHealth {
    Healthy,
    Disabled,
    Cooling { until_unix_ms: u64 },
    Failed { code: String },
}

#[derive(Debug, Clone)]
pub struct CredentialContext {
    pub connection_id: String,
    pub now_unix_ms: u64,
    pub sticky_key: Option<String>,
    pub exclude: BTreeSet<String>,
}

impl CredentialContext {
    pub fn new(connection_id: impl Into<String>, now_unix_ms: u64) -> Self {
        Self {
            connection_id: connection_id.into(),
            now_unix_ms,
            sticky_key: None,
            exclude: BTreeSet::new(),
        }
    }

    pub fn with_sticky(mut self, key: impl Into<String>) -> Self {
        self.sticky_key = Some(key.into());
        self
    }

    pub fn excluding(mut self, ids: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.exclude = ids.into_iter().map(Into::into).collect();
        self
    }
}

#[derive(Default)]
struct RuntimeState {
    cooldown_until_unix_ms: Option<u64>,
    last_error_code: Option<String>,
    in_flight: u32,
}

pub struct CredentialPool {
    credentials: Mutex<BTreeMap<String, ProviderCredential>>,
    state: Mutex<BTreeMap<String, RuntimeState>>,
    rr_counters: Mutex<BTreeMap<(String, i32), u64>>,
    sticky: Mutex<BTreeMap<String, String>>,
    secrets: Arc<dyn SecretStore>,
}

impl CredentialPool {
    pub fn new(secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            credentials: Mutex::new(BTreeMap::new()),
            state: Mutex::new(BTreeMap::new()),
            rr_counters: Mutex::new(BTreeMap::new()),
            sticky: Mutex::new(BTreeMap::new()),
            secrets,
        }
    }

    /// Insert or replace credential metadata. Safe on a shared [`Arc`] pool.
    pub fn upsert(&self, credential: ProviderCredential) -> Result<(), AiError> {
        if credential.weight == 0 {
            return Err(AiError::invalid_request(format!(
                "credential `{}` weight must be > 0",
                credential.id
            )));
        }
        let mut credentials = self.credentials.lock().expect("credential catalog");
        if credentials.values().any(|c| {
            c.connection_id == credential.connection_id
                && c.label == credential.label
                && c.id != credential.id
        }) {
            return Err(AiError::invalid_request(format!(
                "duplicate credential label `{}` on connection `{}`",
                credential.label, credential.connection_id
            )));
        }
        credentials.insert(credential.id.clone(), credential);
        Ok(())
    }

    pub fn remove(&self, id: &str) -> bool {
        self.credentials
            .lock()
            .expect("credential catalog")
            .remove(id)
            .is_some()
    }

    pub fn get(&self, id: &str) -> Option<ProviderCredential> {
        self.credentials
            .lock()
            .expect("credential catalog")
            .get(id)
            .cloned()
    }

    pub fn list(&self) -> Vec<ProviderCredential> {
        self.credentials
            .lock()
            .expect("credential catalog")
            .values()
            .cloned()
            .collect()
    }

    pub fn health(&self, id: &str, now_unix_ms: u64) -> Option<CredentialHealth> {
        let credentials = self.credentials.lock().expect("credential catalog");
        let cred = credentials.get(id)?;
        if !cred.enabled {
            return Some(CredentialHealth::Disabled);
        }
        let state = self.state.lock().expect("credential state");
        let runtime = state.get(id);
        if let Some(until) = runtime.and_then(|s| s.cooldown_until_unix_ms) {
            if until > now_unix_ms {
                return Some(CredentialHealth::Cooling {
                    until_unix_ms: until,
                });
            }
        }
        if let Some(code) = runtime.and_then(|s| s.last_error_code.clone()) {
            // Only credential-scoped failures make a key unhealthy; a rejected
            // request or model capability error says nothing about the secret.
            if matches!(
                code.as_str(),
                "AI_PROVIDER_AUTH"
                    | "AI_CREDENTIAL_MISSING"
                    | "AI_RATE_LIMITED"
                    | "AI_QUOTA_EXHAUSTED"
                    | "AI_ALL_CREDENTIALS_COOLING"
            ) {
                return Some(CredentialHealth::Failed { code });
            }
        }
        Some(CredentialHealth::Healthy)
    }

    pub async fn select(&self, ctx: &CredentialContext) -> Result<SelectedCredential, AiError> {
        let credentials = self.credentials.lock().expect("credential catalog").clone();

        if let Some(sticky_key) = &ctx.sticky_key {
            let sticky_id = self
                .sticky
                .lock()
                .expect("sticky map")
                .get(sticky_key)
                .cloned();
            if let Some(id) = sticky_id {
                if !ctx.exclude.contains(&id) {
                    if let Some(cred) = credentials.get(&id) {
                        if cred.connection_id == ctx.connection_id
                            && self.is_eligible(cred, ctx.now_unix_ms)
                        {
                            return self.lease(cred, SelectReason::Sticky).await;
                        }
                    }
                }
            }
        }

        let mut candidates: Vec<&ProviderCredential> = credentials
            .values()
            .filter(|c| {
                c.connection_id == ctx.connection_id
                    && !ctx.exclude.contains(&c.id)
                    && self.is_eligible(c, ctx.now_unix_ms)
            })
            .collect();

        if candidates.is_empty() {
            let cooling_only = credentials.values().any(|c| {
                c.connection_id == ctx.connection_id
                    && c.enabled
                    && !ctx.exclude.contains(&c.id)
                    && matches!(
                        self.health(&c.id, ctx.now_unix_ms),
                        Some(CredentialHealth::Cooling { .. })
                    )
            });
            let code = if cooling_only {
                error_codes::AI_ALL_CREDENTIALS_COOLING
            } else {
                error_codes::AI_CREDENTIAL_MISSING
            };
            return Err(AiError::new(
                code,
                format!(
                    "no eligible credentials for connection `{}`",
                    ctx.connection_id
                ),
            ));
        }

        candidates.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
        let top_priority = candidates[0].priority;
        let same_priority: Vec<&ProviderCredential> = candidates
            .into_iter()
            .filter(|c| c.priority == top_priority)
            .collect();

        let selected = if same_priority.len() == 1 {
            (same_priority[0], SelectReason::Priority)
        } else {
            let chosen = self.weighted_pick(&ctx.connection_id, top_priority, &same_priority);
            (chosen, SelectReason::WeightedRoundRobin)
        };

        let selected = self.lease(selected.0, selected.1).await?;
        if let Some(sticky_key) = &ctx.sticky_key {
            self.sticky
                .lock()
                .expect("sticky map")
                .insert(sticky_key.clone(), selected.lease.credential_id.clone());
        }
        Ok(selected)
    }

    pub fn record_success(&self, credential_id: &str) {
        let mut state = self.state.lock().expect("credential state");
        let entry = state.entry(credential_id.to_string()).or_default();
        entry.cooldown_until_unix_ms = None;
        entry.last_error_code = None;
        entry.in_flight = entry.in_flight.saturating_sub(1);
    }

    pub fn record_failure(&self, credential_id: &str, code: &str) {
        let mut state = self.state.lock().expect("credential state");
        let entry = state.entry(credential_id.to_string()).or_default();
        entry.last_error_code = Some(code.to_string());
        entry.in_flight = entry.in_flight.saturating_sub(1);
    }

    pub fn cool_down(&self, credential_id: &str, until_unix_ms: u64, code: Option<&str>) {
        let mut state = self.state.lock().expect("credential state");
        let entry = state.entry(credential_id.to_string()).or_default();
        entry.cooldown_until_unix_ms = Some(until_unix_ms);
        if let Some(code) = code {
            entry.last_error_code = Some(code.to_string());
        }
    }

    fn is_eligible(&self, cred: &ProviderCredential, now_unix_ms: u64) -> bool {
        if !cred.enabled {
            return false;
        }
        let state = self.state.lock().expect("credential state");
        if let Some(runtime) = state.get(&cred.id) {
            if let Some(until) = runtime.cooldown_until_unix_ms {
                if until > now_unix_ms {
                    return false;
                }
            }
            if let Some(max) = cred.limits.max_concurrency {
                if runtime.in_flight >= max {
                    return false;
                }
            }
        }
        true
    }

    fn weighted_pick<'a>(
        &self,
        connection_id: &str,
        priority: i32,
        candidates: &[&'a ProviderCredential],
    ) -> &'a ProviderCredential {
        let total_weight: u64 = candidates.iter().map(|c| c.weight as u64).sum();
        let mut counters = self.rr_counters.lock().expect("rr counters");
        let counter = counters
            .entry((connection_id.to_string(), priority))
            .or_insert(0);
        let slot = *counter % total_weight.max(1);
        *counter = counter.saturating_add(1);

        let mut acc = 0u64;
        for cred in candidates {
            acc += cred.weight as u64;
            if slot < acc {
                return cred;
            }
        }
        candidates[0]
    }

    async fn lease(
        &self,
        cred: &ProviderCredential,
        reason: SelectReason,
    ) -> Result<SelectedCredential, AiError> {
        let secret = self.secrets.resolve(&cred.secret_ref).await.map_err(|e| {
            AiError::new(
                error_codes::AI_CREDENTIAL_MISSING,
                format!("credential `{}` secret unavailable: {e}", cred.id),
            )
        })?;
        {
            let mut state = self.state.lock().expect("credential state");
            let entry = state.entry(cred.id.clone()).or_default();
            entry.in_flight = entry.in_flight.saturating_add(1);
        }
        Ok(SelectedCredential {
            lease: CredentialLease {
                credential_id: cred.id.clone(),
                secret,
            },
            reason,
        })
    }
}
