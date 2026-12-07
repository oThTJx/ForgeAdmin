//! Model gateway build/reload + vault-preferring OpenAI-compat provider.

use crate::ai_policy::SharedModelGateway;
use forge_model::{AiConfig, ModelGateway, OpenAiCompatProvider};
use std::sync::Arc;

/// Rebuild providers from live config + vault (Admin HotSwap).
pub fn build_model_gateway(
    ai: &AiConfig,
    ai_vault: forge_module_integrations::SharedAiVault,
) -> Result<ModelGateway, String> {
    if !ai.enabled() {
        return ModelGateway::new(ai.clone()).map_err(|e| format!("model gateway: {e}"));
    }
    let mut gateway = ModelGateway::new(ai.clone()).map_err(|e| format!("model gateway: {e}"))?;
    for provider_name in ai.providers.keys() {
        let env_provider = match OpenAiCompatProvider::from_ai_config(ai, provider_name) {
            Ok(p) => p,
            Err(_) => {
                let base = ai
                    .effective_base_url(provider_name)
                    .map_err(|e| format!("provider `{provider_name}`: {e}"))?;
                OpenAiCompatProvider::with_base_url(&base, "")
                    .map_err(|e| format!("provider `{provider_name}` base url: {e}"))?
            }
        };
        let provider = VaultPreferProvider {
            vault: ai_vault.clone(),
            fallback: env_provider,
            provider_name: provider_name.clone(),
        };
        gateway = gateway.with_provider(provider_name.clone(), Arc::new(provider));
    }
    Ok(gateway)
}

pub fn reload_model_gateway(
    shared_gw: &SharedModelGateway,
    ai: &AiConfig,
    ai_vault: forge_module_integrations::SharedAiVault,
) -> Result<(), String> {
    let next = build_model_gateway(ai, ai_vault)?;
    shared_gw.replace(Arc::new(next));
    Ok(())
}

/// Prefer Admin vault credentials for this provider name (`ai.{name}` / legacy openai); else profile env key.
struct VaultPreferProvider {
    vault: forge_module_integrations::SharedAiVault,
    fallback: forge_model::OpenAiCompatProvider,
    provider_name: String,
}

impl forge_model::Provider for VaultPreferProvider {
    fn complete<'a>(
        &'a self,
        req: forge_model::CompletionRequest,
    ) -> forge_model::ProviderFuture<'a> {
        Box::pin(async move {
            let snap = {
                let state = self.vault.get();
                state.get(self.provider_name.as_str()).cloned().or_else(|| {
                    // Legacy single-card vault was keyed as `openai`.
                    if self.provider_name == "openai" {
                        state.get("openai").cloned()
                    } else {
                        None
                    }
                })
            };
            if let Some(snap) = snap {
                if snap.api_key.trim().is_empty() {
                    return Err(forge_model::ProviderError::Invalid(format!(
                        "AI vault for `{}` has an empty api key; set env key or fix 大模型 → 供应商",
                        self.provider_name
                    )));
                }
                let live = forge_model::OpenAiCompatProvider::with_base_url(
                    &snap.base_url,
                    snap.api_key.clone(),
                )
                .map_err(|e| forge_model::ProviderError::Invalid(e.to_string()))?;
                return live.complete(req).await;
            }
            if self.fallback.api_key().trim().is_empty() {
                return Err(forge_model::ProviderError::Invalid(format!(
                    "missing credentials for `{}`: set env key or enable vault (大模型 → 供应商)",
                    self.provider_name
                )));
            }
            self.fallback.complete(req).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_compose::ProfileManifest;
    use forge_model::load_ai_config;
    use forge_module_integrations::empty_ai_vault;

    #[test]
    fn model_gateway_boots_without_env_key_for_vault_hotswap() {
        let manifest: ProfileManifest = toml::from_str(
            r#"
name = "test"
bundles = ["base"]
[ai]
default = "test/model"
[ai.purposes]
tool_use = "test/model"
[ai.providers.test]
base_url = "http://127.0.0.1:9/v1"
api_key_env = "FORGE_ASSISTANT_TEST_MISSING_KEY"
[[ai.models]]
id = "test/model"
provider = "test"
tools = true
json_schema = true
vision = false
streaming = false
context_window = 8192
cost_per_1k_input = 0.0
cost_per_1k_output = 0.0
"#,
        )
        .expect("manifest");
        std::env::remove_var("FORGE_ASSISTANT_TEST_MISSING_KEY");
        let ai = load_ai_config(&manifest).expect("ai");
        build_model_gateway(&ai, empty_ai_vault()).expect("boot without env key");
    }
}
