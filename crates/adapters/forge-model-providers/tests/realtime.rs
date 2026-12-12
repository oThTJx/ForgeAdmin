use forge_model::{
    ConformanceState, CredentialLease, EndpointBinding, HttpMethod, ModelDeployment,
    OperationCapabilities, ParameterOverrides, ProviderAdapter, ProviderConnection,
};
use forge_model_providers::{GuardedHttpClient, OpenAiRealtimeAdapter};
use forge_module_ai_api::{
    AdapterId, BillingScheme, InputModality, OperationKind, OutputModality, RealtimeClientEvent,
    RealtimeRequest, RealtimeServerEvent,
};
use forge_secret::SecretString;

fn fixture() -> (ProviderConnection, ModelDeployment, CredentialLease) {
    let connection = ProviderConnection {
        id: "openai".into(),
        preset_id: Some("openai".into()),
        display_name: "OpenAI".into(),
        base_url: "https://api.openai.com".into(),
        enabled: true,
    };
    let deployment = ModelDeployment {
        id: "realtime".into(),
        alias: "realtime".into(),
        connection_id: "openai".into(),
        upstream_model: "gpt-realtime".into(),
        operation: OperationKind::Realtime,
        enabled: true,
        endpoint: EndpointBinding {
            adapter_id: AdapterId::new("openai_realtime"),
            endpoint_path: "/v1/realtime".into(),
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
        conformance: ConformanceState::ContractFirst,
    };
    let credential = CredentialLease {
        credential_id: "c1".into(),
        secret: SecretString::new("sk-test"),
    };
    (connection, deployment, credential)
}

#[tokio::test]
async fn handshake_event_mapping_and_close() {
    let adapter = OpenAiRealtimeAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = fixture();
    assert_eq!(deployment.conformance, ConformanceState::ContractFirst);
    assert!(adapter.supports(OperationKind::Realtime));

    let request = RealtimeRequest {
        input_modalities: vec![InputModality::Text, InputModality::Audio],
        output_modalities: vec![OutputModality::Text, OutputModality::Audio],
        ..Default::default()
    };
    let mut session = adapter
        .open_realtime(&connection, &deployment, &credential, &request)
        .await
        .unwrap();

    match session.recv().await.unwrap() {
        RealtimeServerEvent::SessionReady { session_id } => {
            assert!(session_id.starts_with("rt_"));
        }
        other => panic!("expected SessionReady, got {other:?}"),
    }

    session
        .send(RealtimeClientEvent::Text {
            text: "hello".into(),
        })
        .await
        .unwrap();
    match session.recv().await.unwrap() {
        RealtimeServerEvent::TextDelta { text } => assert_eq!(text, "hello"),
        other => panic!("unexpected {other:?}"),
    }

    session
        .send(RealtimeClientEvent::Audio {
            pcm16: vec![1, 2, 3],
        })
        .await
        .unwrap();
    match session.recv().await.unwrap() {
        RealtimeServerEvent::AudioDelta { pcm16 } => assert_eq!(pcm16, vec![1, 2, 3]),
        other => panic!("unexpected {other:?}"),
    }

    session.close().await.unwrap();
    let err = session
        .send(RealtimeClientEvent::Text {
            text: "nope".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), "AI_CANCELLED");
}

#[tokio::test]
async fn invoke_path_is_rejected() {
    let adapter = OpenAiRealtimeAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = fixture();
    let request = forge_module_ai_api::ModelRequest::Chat(forge_module_ai_api::ChatRequest {
        items: vec![],
        prompt: None,
        tools: vec![],
        params: Default::default(),
        provider_options: serde_json::Value::Null,
        prompt_vars: Default::default(),
    });
    let err = adapter
        .invoke(forge_model::AdapterCall {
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
        .unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_REQUEST");
}
