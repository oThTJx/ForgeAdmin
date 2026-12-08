//! Admin AI policy: providers / models / purpose routing.

use crate::ai_policy::{
    apply_overlay, document_from_live, vault_key_for_provider, AiPolicyStore, SharedAiConfig,
    SharedModelGateway,
};
use crate::wiring::ai::reload_model_gateway;
use axum::extract::{Path, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_model::{
    ai_config_from_document, resolve, AiConfig, LimitsDocument, ModelDocument, ProviderDocument,
    Purpose, Requirements,
};
use forge_module_integrations::{SharedAiVault, SharedConnections};
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

fn require_perm(user: &CurrentUser, code: &str) -> Result<(), WebError> {
    if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
    {
        Ok(())
    } else {
        Err(WebError::Forbidden("missing permission".into()))
    }
}

fn map_cfg(err: forge_model::ConfigError) -> WebError {
    WebError::BadRequest(err.to_string())
}

fn publish(
    ai: &SharedAiConfig,
    gw: &SharedModelGateway,
    vault: &SharedAiVault,
    next: AiConfig,
) -> Result<(), WebError> {
    reload_model_gateway(gw, &next, vault.clone()).map_err(WebError::Internal)?;
    ai.replace(Arc::new(next));
    Ok(())
}

async fn configured_providers(
    store: &SharedConnections,
    providers: &HashMap<String, ProviderDocument>,
) -> Result<Vec<Value>, WebError> {
    let mut out = Vec::new();
    for (name, p) in providers {
        let vault_key = vault_key_for_provider(name);
        let row = store.get(&vault_key).await.map_err(WebError::Internal)?;
        let legacy = if name == "openai" {
            store
                .get("openai_compat")
                .await
                .map_err(WebError::Internal)?
        } else {
            None
        };
        let secrets = row
            .as_ref()
            .map(|r| r.secret_fields.clone())
            .or_else(|| legacy.as_ref().map(|r| r.secret_fields.clone()))
            .unwrap_or_default();
        out.push(json!({
            "name": name,
            "base_url": p.base_url,
            "api_key_env": p.api_key_env,
            "gateway_url": p.gateway_url,
            "api_key_configured": secrets.iter().any(|s| s == "api_key"),
            "vault_key": vault_key,
        }));
    }
    out.sort_by(|a, b| {
        a.get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .cmp(b.get("name").and_then(|v| v.as_str()).unwrap_or(""))
    });
    Ok(out)
}

pub async fn get_policy(
    user: CurrentUser,
    State(ai): State<SharedAiConfig>,
    State(store): State<SharedConnections>,
    State(policy_store): State<Arc<AiPolicyStore>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.ai.access")
        .or_else(|_| require_perm(&user, "integrations.access"))?;
    let live = ai.get();
    let overlay = policy_store
        .load_overlay()
        .await
        .map_err(WebError::Internal)?;
    let source = if overlay.is_some() {
        "overlay"
    } else {
        "profile"
    };
    let doc = document_from_live(live.as_ref());
    let providers = configured_providers(&store, &doc.providers).await?;
    Ok(Json(json!({
        "source": source,
        "enabled": live.enabled(),
        "default": doc.default,
        "gateway_url": doc.gateway_url,
        "limits": doc.limits,
        "purposes": doc.purposes,
        "fallback": doc.fallback,
        "models": doc.models,
        "providers": providers,
        "purposes_catalog": [
            "chat", "tool_use", "summarize", "embed", "rerank", "extract", "judge"
        ],
    })))
}

#[derive(Deserialize)]
pub struct ProvidersPut {
    pub providers: HashMap<String, ProviderDocument>,
    /// Optional api_key per provider name (`null` clears; omit to keep).
    #[serde(default)]
    pub secrets: BTreeMap<String, Option<String>>,
}

pub async fn put_providers(
    user: CurrentUser,
    State(ai): State<SharedAiConfig>,
    State(gw): State<SharedModelGateway>,
    State(store): State<SharedConnections>,
    State(vault): State<SharedAiVault>,
    State(policy_store): State<Arc<AiPolicyStore>>,
    Json(body): Json<ProvidersPut>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    let live = ai.get();
    let mut doc = document_from_live(live.as_ref());
    if !live.enabled() && body.providers.is_empty() {
        return Err(WebError::BadRequest("providers required".into()));
    }
    doc.providers = body.providers;
    for provider in doc.providers.values() {
        crate::http::egress::validate_provider_base_url(provider.base_url.trim())
            .map_err(WebError::BadRequest)?;
    }
    let next = ai_config_from_document(doc.clone()).map_err(map_cfg)?;
    policy_store
        .save_overlay(&doc)
        .await
        .map_err(WebError::Internal)?;

    for (name, provider) in &doc.providers {
        let vault_key = vault_key_for_provider(name);
        let mut secrets = BTreeMap::new();
        if let Some(secret) = body.secrets.get(name) {
            secrets.insert("api_key".into(), secret.clone());
        }
        store
            .upsert(
                &vault_key,
                "ai",
                true,
                json!({ "base_url": provider.base_url }),
                secrets,
            )
            .await
            .map_err(WebError::Internal)?;
    }

    let mut state = (*vault.get()).clone();
    for (name, provider) in &doc.providers {
        if let Some(secret) = body.secrets.get(name) {
            if let Some(key) = secret.as_ref().filter(|s| !s.is_empty()) {
                state.insert(
                    name.clone(),
                    forge_module_integrations::AiVaultSnapshot {
                        api_key: key.clone(),
                        base_url: provider.base_url.clone(),
                        default_model: String::new(),
                    },
                );
            } else if (secret.is_none() || secret.as_ref().is_some_and(|s| s.is_empty()))
                && body.secrets.contains_key(name)
            {
                state.remove(name);
            }
        } else if let Some(snap) = state.by_provider.get_mut(name) {
            snap.base_url = provider.base_url.clone();
        }
    }
    vault.replace(Arc::new(state));
    publish(&ai, &gw, &vault, next)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ModelsPut {
    pub models: Vec<ModelDocument>,
}

pub async fn put_models(
    user: CurrentUser,
    State(ai): State<SharedAiConfig>,
    State(gw): State<SharedModelGateway>,
    State(vault): State<SharedAiVault>,
    State(policy_store): State<Arc<AiPolicyStore>>,
    Json(body): Json<ModelsPut>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    let live = ai.get();
    let mut doc = document_from_live(live.as_ref());
    doc.models = body.models;
    let next = ai_config_from_document(doc.clone()).map_err(map_cfg)?;
    policy_store
        .save_overlay(&doc)
        .await
        .map_err(WebError::Internal)?;
    publish(&ai, &gw, &vault, next)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct RoutingPut {
    pub default: String,
    #[serde(default)]
    pub gateway_url: Option<String>,
    #[serde(default)]
    pub purposes: HashMap<String, String>,
    #[serde(default)]
    pub fallback: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub limits: Option<LimitsDocument>,
}

pub async fn put_routing(
    user: CurrentUser,
    State(ai): State<SharedAiConfig>,
    State(gw): State<SharedModelGateway>,
    State(vault): State<SharedAiVault>,
    State(policy_store): State<Arc<AiPolicyStore>>,
    Json(body): Json<RoutingPut>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    let live = ai.get();
    let mut doc = document_from_live(live.as_ref());
    doc.default = Some(body.default);
    doc.gateway_url = body.gateway_url;
    doc.purposes = body.purposes;
    doc.fallback = body.fallback;
    doc.limits = body.limits;
    let next = ai_config_from_document(doc.clone()).map_err(map_cfg)?;
    policy_store
        .save_overlay(&doc)
        .await
        .map_err(WebError::Internal)?;
    publish(&ai, &gw, &vault, next)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ResolveIn {
    pub purpose: String,
    #[serde(default)]
    pub need_tools: bool,
    #[serde(default)]
    pub need_json_schema: bool,
    #[serde(default)]
    pub need_vision: bool,
    #[serde(default)]
    pub min_context: u32,
}

pub async fn resolve_purpose(
    user: CurrentUser,
    State(ai): State<SharedAiConfig>,
    Json(body): Json<ResolveIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.ai.access")
        .or_else(|_| require_perm(&user, "integrations.access"))?;
    let purpose = Purpose::parse(&body.purpose)
        .ok_or_else(|| WebError::BadRequest(format!("unknown purpose `{}`", body.purpose)))?;
    let live = ai.get();
    let req = Requirements {
        tools: body.need_tools,
        json_schema: body.need_json_schema,
        vision: body.need_vision,
        min_context: body.min_context,
    };
    match resolve(live.as_ref(), purpose, req) {
        Ok(model) => {
            let desc = live.registry.get(model.as_str());
            Ok(Json(json!({
                "ok": true,
                "purpose": purpose.as_str(),
                "model": model.0,
                "provider": desc.map(|d| d.provider.clone()),
                "capabilities": desc.map(|d| d.capabilities),
            })))
        }
        Err(err) => Ok(Json(json!({
            "ok": false,
            "purpose": purpose.as_str(),
            "error": err.to_string(),
        }))),
    }
}

pub async fn reset_policy(
    user: CurrentUser,
    State(ai): State<SharedAiConfig>,
    State(gw): State<SharedModelGateway>,
    State(vault): State<SharedAiVault>,
    State(policy_store): State<Arc<AiPolicyStore>>,
    State(baseline): State<Arc<AiConfig>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    policy_store
        .clear_overlay()
        .await
        .map_err(WebError::Internal)?;
    let (cfg, source) = apply_overlay(baseline.as_ref(), None).map_err(map_cfg)?;
    publish(&ai, &gw, &vault, cfg)?;
    Ok(Json(json!({ "ok": true, "source": source })))
}

pub async fn test_provider(
    user: CurrentUser,
    Path(name): Path<String>,
    State(ai): State<SharedAiConfig>,
    State(store): State<SharedConnections>,
    State(vault): State<SharedAiVault>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    let live = ai.get();
    let provider = live.providers.get(&name).ok_or(WebError::NotFound)?;
    let vault_key = vault_key_for_provider(&name);
    let key = if let Some(snap) = vault.get().get(&name) {
        snap.api_key.clone()
    } else if let Some(s) = store
        .secret(&vault_key, "api_key")
        .await
        .map_err(WebError::Internal)?
        .filter(|s| !s.is_empty())
    {
        s
    } else if name == "openai" {
        if let Some(s) = store
            .secret("openai_compat", "api_key")
            .await
            .map_err(WebError::Internal)?
            .filter(|s| !s.is_empty())
        {
            s
        } else {
            std::env::var(&provider.api_key_env).map_err(|_| {
                WebError::BadRequest(format!(
                    "missing api key for `{name}` (vault or env `{}`)",
                    provider.api_key_env
                ))
            })?
        }
    } else {
        std::env::var(&provider.api_key_env).map_err(|_| {
            WebError::BadRequest(format!(
                "missing api key for `{name}` (vault or env `{}`)",
                provider.api_key_env
            ))
        })?
    };
    if key.trim().is_empty() {
        return Err(WebError::BadRequest("empty api key".into()));
    }
    let base = live
        .effective_base_url(&name)
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    if base.trim().is_empty() {
        return Err(WebError::BadRequest("base_url required".into()));
    }
    crate::http::egress::validate_provider_base_url(base.trim()).map_err(WebError::BadRequest)?;
    // Lightweight reachability: GET models list when OpenAI-compat (no redirects).
    let url = format!("{}/models", base.trim_end_matches('/'));
    let client = crate::http::egress::guarded_client().map_err(WebError::Internal)?;
    let res = client
        .get(&url)
        .bearer_auth(&key)
        .send()
        .await
        .map_err(|e| WebError::BadRequest(format!("probe failed: {e}")))?;
    let status = res.status().as_u16();
    if !(200..500).contains(&status) {
        return Err(WebError::BadRequest(format!(
            "probe HTTP {status} from {url}"
        )));
    }
    Ok(Json(json!({
        "ok": true,
        "provider": name,
        "base_url": base,
        "http_status": status,
        "api_key_configured": true,
    })))
}

/// Typed state for `/admin/ai/*` routes.
#[derive(Clone)]
pub struct AiPolicyHttpState {
    pub ai: SharedAiConfig,
    pub gw: SharedModelGateway,
    pub store: SharedConnections,
    pub vault: SharedAiVault,
    pub policy_store: Arc<AiPolicyStore>,
    pub baseline: Arc<AiConfig>,
}

macro_rules! ai_from_ref {
    ($field:ident, $ty:ty) => {
        impl axum::extract::FromRef<AiPolicyHttpState> for $ty {
            fn from_ref(state: &AiPolicyHttpState) -> Self {
                state.$field.clone()
            }
        }
    };
}
ai_from_ref!(ai, SharedAiConfig);
ai_from_ref!(gw, SharedModelGateway);
ai_from_ref!(store, SharedConnections);
ai_from_ref!(vault, SharedAiVault);
ai_from_ref!(policy_store, Arc<AiPolicyStore>);
ai_from_ref!(baseline, Arc<AiConfig>);

/// Protected AI policy routes (state already applied).
pub fn protected_routes(state: AiPolicyHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/ai/policy")
        .route(Method::PUT, "/admin/ai/providers")
        .route(Method::PUT, "/admin/ai/models")
        .route(Method::PUT, "/admin/ai/routing")
        .route(Method::POST, "/admin/ai/resolve")
        .route(Method::POST, "/admin/ai/reset")
        .route(Method::POST, "/admin/ai/providers/{id}/test");
    let router = Router::new()
        .route("/admin/ai/policy", get(get_policy))
        .route("/admin/ai/providers", put(put_providers))
        .route("/admin/ai/models", put(put_models))
        .route("/admin/ai/routing", put(put_routing))
        .route("/admin/ai/resolve", post(resolve_purpose))
        .route("/admin/ai/reset", post(reset_policy))
        .route("/admin/ai/providers/{id}/test", post(test_provider))
        .with_state(state);
    RouterContribution::new(router, catalog)
}
