use std::sync::Arc;

use forge_model::{
    AdapterCall, AdapterOutcome, AdapterRegistry, ConformanceState, CredentialLease,
    EndpointBinding, HttpMethod, ModelDeployment, OperationCapabilities, ParameterOverrides,
    ProviderAdapter, ProviderConnection,
};
use forge_module_ai_api::{
    AdapterId, BillingScheme, ChatItem, ChatRequest, ContentPart, MessageRole, ModelOutput,
    ModelRequest, OperationKind, ProviderFeedback, Usage,
};
use forge_secret::SecretString;

struct StubAdapter {
    id: AdapterId,
    supports_chat: bool,
}

impl ProviderAdapter for StubAdapter {
    fn id(&self) -> &AdapterId {
        &self.id
    }

    fn supports(&self, operation: OperationKind) -> bool {
        self.supports_chat && operation == OperationKind::Chat
    }

    fn invoke<'a>(&'a self, _call: AdapterCall<'a>) -> forge_model::AdapterFuture<'a> {
        Box::pin(async {
            Ok(AdapterOutcome {
                output: ModelOutput::Text { text: "ok".into() },
                usage: Usage::default(),
                feedback: ProviderFeedback::default(),
                provider_request_id: Some("req_1".into()),
                finish_reason: Some("stop".into()),
            })
        })
    }
}

#[test]
fn registry_rejects_duplicate_adapter_ids() {
    let mut registry = AdapterRegistry::new();
    let a = Arc::new(StubAdapter {
        id: AdapterId::new("openai_chat"),
        supports_chat: true,
    });
    registry.register(a.clone()).unwrap();
    let err = match registry.register(a) {
        Err(e) => e,
        Ok(_) => panic!("expected duplicate adapter error"),
    };
    assert_eq!(err.code(), "AI_INVALID_REQUEST");
    assert!(err.message().contains("duplicate"));
}

#[test]
fn missing_adapter_id_fails_closed() {
    let registry = AdapterRegistry::new();
    let err = match registry.get(&AdapterId::new("missing")) {
        Err(e) => e,
        Ok(_) => panic!("expected missing adapter error"),
    };
    assert_eq!(err.code(), "AI_INVALID_REQUEST");
}

#[tokio::test]
async fn unsupported_lifecycle_methods_return_stable_code() {
    let adapter: Arc<dyn ProviderAdapter> = Arc::new(StubAdapter {
        id: AdapterId::new("openai_chat"),
        supports_chat: true,
    });
    let connection = ProviderConnection {
        id: "openai".into(),
        preset_id: None,
        display_name: "OpenAI".into(),
        base_url: "https://api.openai.com/v1".into(),
        enabled: true,
    };
    let deployment = ModelDeployment {
        id: "chat".into(),
        alias: "chat".into(),
        connection_id: "openai".into(),
        upstream_model: "gpt".into(),
        operation: OperationKind::Chat,
        enabled: true,
        endpoint: EndpointBinding {
            adapter_id: AdapterId::new("openai_chat"),
            endpoint_path: "/chat/completions".into(),
            method: HttpMethod::Post,
            stream_path: None,
        },
        capabilities: OperationCapabilities::default(),
        billing: BillingScheme::Tokens {
            input_per_million: 1.0,
            output_per_million: 1.0,
            cached_input_per_million: None,
        },
        default_params: ParameterOverrides::default(),
        conformance: ConformanceState::Passed,
    };
    let credential = CredentialLease {
        credential_id: "c1".into(),
        secret: SecretString::new("sk-test"),
    };
    let request = ModelRequest::Chat(ChatRequest {
        items: vec![ChatItem::Message {
            role: MessageRole::User,
            content: vec![ContentPart::Text { text: "hi".into() }],
        }],
        prompt: None,
        tools: vec![],
        params: Default::default(),
        provider_options: serde_json::Value::Null,
        prompt_vars: Default::default(),
    });
    let call = AdapterCall {
        connection: &connection,
        deployment: &deployment,
        endpoint: &deployment.endpoint,
        credential: &credential,
        request: &request,
        deadline: None,
        params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
        meta: Default::default(),
    };
    let _ = adapter.invoke(call).await.unwrap();

    let media_err = match adapter
        .start_media(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &request,
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
    {
        Err(e) => e,
        Ok(_) => panic!("expected unsupported media"),
    };
    assert_eq!(media_err.code(), "AI_UNSUPPORTED_OPERATION");

    let realtime_err = match adapter
        .open_realtime(&connection, &deployment, &credential, &Default::default())
        .await
    {
        Err(e) => e,
        Ok(_) => panic!("expected unsupported realtime"),
    };
    assert_eq!(realtime_err.code(), "AI_UNSUPPORTED_OPERATION");
}

#[test]
fn credential_lease_debug_redacts_secret() {
    let lease = CredentialLease {
        credential_id: "c1".into(),
        secret: SecretString::new("sk-super-secret"),
    };
    let debug = format!("{lease:?}");
    assert!(!debug.contains("sk-super-secret"));
}
