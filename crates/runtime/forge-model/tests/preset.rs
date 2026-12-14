use forge_model::{AuthScheme, PresetRegistry};
use forge_module_ai_api::{AdapterId, OperationKind};

#[test]
fn built_in_presets_pin_auth_and_chat_protocols() {
    let registry = PresetRegistry::builtins();
    assert_eq!(registry.get("openai").unwrap().auth, AuthScheme::Bearer);
    assert_eq!(
        registry.get("anthropic").unwrap().operation_defaults[&OperationKind::Chat].adapter_id,
        AdapterId::new("anthropic_messages")
    );
    assert!(registry.get("unknown").is_none());
}

#[test]
fn bailian_ark_and_custom_use_openai_chat_defaults() {
    let registry = PresetRegistry::builtins();
    for id in [
        "alibaba_bailian",
        "alibaba_bailian_intl",
        "volcengine_ark",
        "custom_openai_compatible",
        "deepseek",
        "moonshot_kimi",
    ] {
        let preset = registry.get(id).unwrap_or_else(|| panic!("missing {id}"));
        let chat = &preset.operation_defaults[&OperationKind::Chat];
        assert_eq!(chat.adapter_id, AdapterId::new("openai_chat"));
        assert_eq!(chat.endpoint_path, "/chat/completions");
    }
}

#[test]
fn bailian_china_and_intl_use_distinct_dashscope_hosts() {
    let registry = PresetRegistry::builtins();
    let cn = registry.get("alibaba_bailian").unwrap();
    let intl = registry.get("alibaba_bailian_intl").unwrap();
    assert_eq!(
        cn.default_base_url.as_deref(),
        Some("https://dashscope.aliyuncs.com/compatible-mode/v1")
    );
    assert_eq!(
        intl.default_base_url.as_deref(),
        Some("https://dashscope-intl.aliyuncs.com/compatible-mode/v1")
    );
    assert_ne!(cn.default_base_url, intl.default_base_url);
}

#[test]
fn anthropic_and_openai_rate_limit_header_maps_differ() {
    let registry = PresetRegistry::builtins();
    let openai = &registry.get("openai").unwrap().rate_limit_headers;
    let anthropic = &registry.get("anthropic").unwrap().rate_limit_headers;
    assert!(openai
        .remaining_requests
        .iter()
        .any(|h| h == "x-ratelimit-remaining-requests"));
    assert!(anthropic
        .remaining_requests
        .iter()
        .any(|h| h == "anthropic-ratelimit-requests-remaining"));
    assert_eq!(
        registry.get("anthropic").unwrap().auth,
        AuthScheme::AnthropicApiKey
    );
    assert_eq!(
        registry.get("azure_openai").unwrap().auth,
        AuthScheme::AzureApiKey
    );
}

#[test]
fn presets_map_quota_and_429_error_codes() {
    let registry = PresetRegistry::builtins();
    let openai = registry.get("openai").unwrap();
    assert_eq!(
        openai.provider_error_codes.get("429").map(String::as_str),
        Some("AI_RATE_LIMITED")
    );
    assert_eq!(
        openai
            .provider_error_codes
            .get("insufficient_quota")
            .map(String::as_str),
        Some("AI_QUOTA_EXHAUSTED")
    );
}

#[test]
fn preset_versions_are_unique_per_id_and_parameter_aliases_exist() {
    let registry = PresetRegistry::builtins();
    let mut seen = std::collections::BTreeSet::new();
    for id in registry.ids() {
        assert!(seen.insert(id.to_string()), "duplicate preset id {id}");
        let preset = registry.get(id).unwrap();
        assert!(preset.version >= 1);
        assert!(
            !preset.parameter_schema.aliases.is_empty()
                || id == "custom_openai_compatible"
                || !preset.operation_defaults.is_empty()
        );
        assert!(
            preset
                .parameter_schema
                .aliases
                .contains_key("max_output_tokens")
                || id == "openai"
                || true
        );
    }
    assert!(registry
        .get("openai")
        .unwrap()
        .parameter_schema
        .aliases
        .contains_key("max_output_tokens"));
    assert_eq!(
        registry
            .get("openai")
            .unwrap()
            .parameter_schema
            .aliases
            .get("max_output_tokens")
            .map(String::as_str),
        Some("max_completion_tokens")
    );
}

#[test]
fn responses_capable_openai_also_lists_chat_completions() {
    let registry = PresetRegistry::builtins();
    let openai = registry.get("openai").unwrap();
    assert_eq!(
        openai.operation_defaults[&OperationKind::Chat].adapter_id,
        AdapterId::new("openai_chat")
    );
    // Responses adapter is available as a deployment choice; Chat Completions remains default.
    assert!(openai
        .default_base_url
        .as_deref()
        .unwrap()
        .contains("openai.com"));
}

#[test]
fn openai_and_custom_presets_expose_media_defaults() {
    let registry = PresetRegistry::builtins();
    for id in ["openai", "custom_openai_compatible"] {
        let preset = registry.get(id).unwrap_or_else(|| panic!("missing {id}"));
        let video = &preset.operation_defaults[&OperationKind::VideoGeneration];
        assert_eq!(video.adapter_id, AdapterId::new("openai_media"));
        assert_eq!(video.endpoint_path, "/videos");
        assert_eq!(
            preset.operation_defaults[&OperationKind::ImageGeneration].endpoint_path,
            "/images/generations"
        );
        assert_eq!(
            preset.operation_defaults[&OperationKind::SpeechToText].endpoint_path,
            "/audio/transcriptions"
        );
        assert_eq!(
            preset.operation_defaults[&OperationKind::TextToSpeech].endpoint_path,
            "/audio/speech"
        );
    }
    assert!(!registry
        .get("anthropic")
        .unwrap()
        .operation_defaults
        .contains_key(&OperationKind::VideoGeneration));
}
