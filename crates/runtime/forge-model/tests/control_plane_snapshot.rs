use std::sync::Arc;

use forge_model::{
    ConformanceState, ControlPlaneCandidate, EndpointBinding, HttpMethod, ModelDeployment,
    OperationCapabilities, ParameterOverrides, PromptCatalog, PromptRecord, ProviderConnection,
    RouteCatalog, RouteDefinition, RouteTarget, SnapshotError, SnapshotStore,
};
use forge_module_ai_api::{AdapterId, BillingScheme, OperationKind, RouteKey};

fn connection(id: &str) -> ProviderConnection {
    ProviderConnection {
        id: id.into(),
        preset_id: Some("openai".into()),
        display_name: id.into(),
        base_url: "https://api.openai.com/v1".into(),
        enabled: true,
    }
}

fn deployment(id: &str, connection_id: &str, op: OperationKind) -> ModelDeployment {
    ModelDeployment {
        id: id.into(),
        alias: id.into(),
        connection_id: connection_id.into(),
        upstream_model: "gpt-4o-mini".into(),
        operation: op,
        enabled: true,
        endpoint: EndpointBinding {
            adapter_id: AdapterId::new("openai_chat"),
            endpoint_path: "/chat/completions".into(),
            method: HttpMethod::Post,
            stream_path: Some("/chat/completions".into()),
        },
        capabilities: OperationCapabilities {
            tools: true,
            json_schema: true,
            streaming: true,
            vision: false,
            context_window: 128_000,
            max_output_tokens: 8192,
            embedding_dimensions: None,
            rerank_max_docs: None,
        },
        billing: BillingScheme::Tokens {
            input_per_million: 0.15,
            output_per_million: 0.6,
            cached_input_per_million: None,
        },
        default_params: ParameterOverrides::default(),
        conformance: ConformanceState::Passed,
    }
}

fn chat_route(key: &str, deployment_id: &str) -> RouteDefinition {
    RouteDefinition {
        key: RouteKey::parse(key).unwrap(),
        display_name: key.to_string(),
        operation: OperationKind::Chat,
        targets: vec![RouteTarget {
            deployment_id: deployment_id.into(),
            enabled: true,
            param_overrides: ParameterOverrides::default(),
        }],
        prompt_binding: None,
        requirements: Default::default(),
        params: ParameterOverrides::default(),
        admission: None,
        budget_policy_id: None,
        version: 1,
        tenant_id: None,
    }
}

#[test]
fn snapshot_build_validates_references_before_publish() {
    let store = SnapshotStore::empty();
    let mut candidate = ControlPlaneCandidate::default();
    candidate
        .connections
        .insert("openai".into(), connection("openai"));
    candidate.deployments.insert(
        "chat".into(),
        deployment("chat", "openai", OperationKind::Chat),
    );
    candidate
        .routes
        .insert_global(chat_route("assistant.operator.chat", "chat"));

    let built = store.build(candidate).expect("valid candidate");
    assert_eq!(built.version, 1);
    store.publish(built);
    assert_eq!(store.live().version, 1);

    let mut bad = ControlPlaneCandidate::default();
    bad.routes
        .insert_global(chat_route("assistant.operator.chat", "missing"));
    let err = store.build(bad).expect_err("missing deployment");
    assert!(matches!(err, SnapshotError::UnknownDeployment(_)));
    assert_eq!(store.live().version, 1);
}

#[test]
fn in_flight_keeps_old_snapshot_while_newer_publishes() {
    let store = SnapshotStore::empty();
    let mut v1 = ControlPlaneCandidate::default();
    v1.connections.insert("openai".into(), connection("openai"));
    v1.deployments.insert(
        "chat".into(),
        deployment("chat", "openai", OperationKind::Chat),
    );
    v1.routes
        .insert_global(chat_route("assistant.operator.chat", "chat"));
    let first = store.build_and_publish(v1).unwrap();
    let held: Arc<_> = store.live();
    assert_eq!(held.version, first.version);

    let mut v2 = ControlPlaneCandidate::default();
    v2.connections.insert("openai".into(), connection("openai"));
    v2.deployments.insert(
        "chat".into(),
        deployment("chat", "openai", OperationKind::Chat),
    );
    v2.deployments.insert(
        "chat2".into(),
        deployment("chat2", "openai", OperationKind::Chat),
    );
    let mut routes = RouteCatalog::default();
    routes.insert_global(chat_route("assistant.operator.chat", "chat2"));
    v2.routes = routes;
    let second = store.build_and_publish(v2).unwrap();

    assert_eq!(held.version, first.version);
    assert_eq!(store.live().version, second.version);
    assert_ne!(held.version, store.live().version);
}

#[test]
fn prompt_binding_must_exist_in_same_candidate() {
    let store = SnapshotStore::empty();
    let mut candidate = ControlPlaneCandidate::default();
    candidate
        .connections
        .insert("openai".into(), connection("openai"));
    candidate.deployments.insert(
        "chat".into(),
        deployment("chat", "openai", OperationKind::Chat),
    );
    let mut route = chat_route("assistant.operator.chat", "chat");
    route.prompt_binding = Some(forge_model::PromptBinding {
        prompt_key: "missing.prompt".into(),
        version: None,
    });
    candidate.routes.insert_global(route);
    let err = store.build(candidate).unwrap_err();
    assert!(matches!(err, SnapshotError::UnknownPrompt(_)));

    let mut ok = ControlPlaneCandidate::default();
    ok.connections.insert("openai".into(), connection("openai"));
    ok.deployments.insert(
        "chat".into(),
        deployment("chat", "openai", OperationKind::Chat),
    );
    ok.prompts = PromptCatalog {
        by_key: [(
            "assistant.system".into(),
            PromptRecord {
                key: "assistant.system".into(),
                active_version: Some("1".into()),
            },
        )]
        .into_iter()
        .collect(),
    };
    let mut route = chat_route("assistant.operator.chat", "chat");
    route.prompt_binding = Some(forge_model::PromptBinding {
        prompt_key: "assistant.system".into(),
        version: None,
    });
    ok.routes.insert_global(route);
    assert!(store.build(ok).is_ok());
}
