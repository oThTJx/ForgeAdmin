use forge_model::{
    ConformanceState, ControlPlaneCandidate, EndpointBinding, HttpMethod, ModelDeployment,
    OperationCapabilities, ParameterOverrides, ProviderConnection, RouteContext, RouteDefinition,
    RouteRequirements, RouteResolveError, RouteResolver, RouteTarget, SnapshotStore,
};
use forge_module_ai_api::{AdapterId, BillingScheme, OperationKind, RouteKey};

fn base_candidate() -> ControlPlaneCandidate {
    let mut candidate = ControlPlaneCandidate::default();
    candidate.connections.insert(
        "openai".into(),
        ProviderConnection {
            id: "openai".into(),
            preset_id: Some("openai".into()),
            display_name: "OpenAI".into(),
            base_url: "https://api.openai.com/v1".into(),
            enabled: true,
        },
    );
    candidate.deployments.insert(
        "chat_tools".into(),
        ModelDeployment {
            id: "chat_tools".into(),
            alias: "chat_tools".into(),
            connection_id: "openai".into(),
            upstream_model: "gpt-4o-mini".into(),
            operation: OperationKind::Chat,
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
        },
    );
    candidate.deployments.insert(
        "chat_plain".into(),
        ModelDeployment {
            id: "chat_plain".into(),
            alias: "chat_plain".into(),
            connection_id: "openai".into(),
            upstream_model: "gpt-4o-mini".into(),
            operation: OperationKind::Chat,
            enabled: true,
            endpoint: EndpointBinding {
                adapter_id: AdapterId::new("openai_chat"),
                endpoint_path: "/chat/completions".into(),
                method: HttpMethod::Post,
                stream_path: None,
            },
            capabilities: OperationCapabilities {
                tools: false,
                json_schema: false,
                streaming: false,
                vision: false,
                context_window: 8_000,
                max_output_tokens: 1024,
                embedding_dimensions: None,
                rerank_max_docs: None,
            },
            billing: BillingScheme::Tokens {
                input_per_million: 0.1,
                output_per_million: 0.2,
                cached_input_per_million: None,
            },
            default_params: ParameterOverrides::default(),
            conformance: ConformanceState::Passed,
        },
    );
    candidate.deployments.insert(
        "embed".into(),
        ModelDeployment {
            id: "embed".into(),
            alias: "embed".into(),
            connection_id: "openai".into(),
            upstream_model: "text-embedding-3-small".into(),
            operation: OperationKind::Embedding,
            enabled: true,
            endpoint: EndpointBinding {
                adapter_id: AdapterId::new("openai_embeddings"),
                endpoint_path: "/embeddings".into(),
                method: HttpMethod::Post,
                stream_path: None,
            },
            capabilities: OperationCapabilities {
                tools: false,
                json_schema: false,
                streaming: false,
                vision: false,
                context_window: 8_000,
                max_output_tokens: 0,
                embedding_dimensions: Some(1536),
                rerank_max_docs: None,
            },
            billing: BillingScheme::Tokens {
                input_per_million: 0.02,
                output_per_million: 0.0,
                cached_input_per_million: None,
            },
            default_params: ParameterOverrides::default(),
            conformance: ConformanceState::Passed,
        },
    );
    candidate
}

#[test]
fn tenant_route_wins_over_global() {
    let store = SnapshotStore::empty();
    let mut candidate = base_candidate();
    let mut global = RouteDefinition {
        key: RouteKey::parse("support.reply").unwrap(),
        owner: "platform".into(),
        operation: OperationKind::Chat,
        targets: vec![RouteTarget {
            deployment_id: "chat_plain".into(),
            enabled: true,
            param_overrides: ParameterOverrides::default(),
        }],
        prompt_binding: None,
        requirements: RouteRequirements::default(),
        params: ParameterOverrides::default(),
        admission: None,
        version: 1,
        tenant_id: None,
    };
    candidate.routes.insert_global(global.clone());
    global.targets[0].deployment_id = "chat_tools".into();
    global.version = 2;
    global.tenant_id = Some("t1".into());
    candidate.routes.insert_tenant("t1", global);
    let snap = store.build_and_publish(candidate).unwrap();

    let resolved = RouteResolver::resolve(
        &snap,
        &RouteContext {
            route: RouteKey::parse("support.reply").unwrap(),
            request_operation: OperationKind::Chat,
            tenant_id: Some("t1".into()),
            streaming: false,
        },
    )
    .unwrap();
    assert_eq!(resolved.definition_version, 2);
    assert_eq!(resolved.ordered_targets[0].deployment.id, "chat_tools");
}

#[test]
fn missing_route_and_kind_mismatch() {
    let store = SnapshotStore::empty();
    let mut candidate = base_candidate();
    candidate.routes.insert_global(RouteDefinition {
        key: RouteKey::parse("knowledge.embed").unwrap(),
        owner: "platform".into(),
        operation: OperationKind::Embedding,
        targets: vec![RouteTarget {
            deployment_id: "embed".into(),
            enabled: true,
            param_overrides: ParameterOverrides::default(),
        }],
        prompt_binding: None,
        requirements: RouteRequirements::default(),
        params: ParameterOverrides::default(),
        admission: None,
        version: 1,
        tenant_id: None,
    });
    let snap = store.build_and_publish(candidate).unwrap();

    let missing = RouteResolver::resolve(
        &snap,
        &RouteContext {
            route: RouteKey::parse("missing.route").unwrap(),
            request_operation: OperationKind::Chat,
            tenant_id: None,
            streaming: false,
        },
    )
    .unwrap_err();
    match missing {
        RouteResolveError::Ai(err) => assert_eq!(err.code(), "AI_ROUTE_NOT_FOUND"),
        other => panic!("unexpected {other:?}"),
    }

    let mismatch = RouteResolver::resolve(
        &snap,
        &RouteContext {
            route: RouteKey::parse("knowledge.embed").unwrap(),
            request_operation: OperationKind::Chat,
            tenant_id: None,
            streaming: false,
        },
    )
    .unwrap_err();
    match mismatch {
        RouteResolveError::Ai(err) => assert_eq!(err.code(), "AI_ROUTE_KIND_MISMATCH"),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn tools_required_excludes_plain_model_and_preserves_order() {
    let store = SnapshotStore::empty();
    let mut candidate = base_candidate();
    candidate.routes.insert_global(RouteDefinition {
        key: RouteKey::parse("assistant.operator.chat").unwrap(),
        owner: "platform".into(),
        operation: OperationKind::Chat,
        targets: vec![
            RouteTarget {
                deployment_id: "chat_plain".into(),
                enabled: true,
                param_overrides: ParameterOverrides::default(),
            },
            RouteTarget {
                deployment_id: "chat_tools".into(),
                enabled: true,
                param_overrides: ParameterOverrides::default(),
            },
        ],
        prompt_binding: None,
        requirements: RouteRequirements {
            tools: true,
            ..Default::default()
        },
        params: ParameterOverrides::default(),
        admission: None,
        version: 1,
        tenant_id: None,
    });
    let snap = store.build_and_publish(candidate).unwrap();
    let resolved = RouteResolver::resolve(
        &snap,
        &RouteContext {
            route: RouteKey::parse("assistant.operator.chat").unwrap(),
            request_operation: OperationKind::Chat,
            tenant_id: None,
            streaming: false,
        },
    )
    .unwrap();
    assert_eq!(resolved.ordered_targets.len(), 1);
    assert_eq!(resolved.ordered_targets[0].deployment.id, "chat_tools");
}

#[test]
fn embedding_route_only_accepts_embedding_deployments() {
    let store = SnapshotStore::empty();
    let mut candidate = base_candidate();
    let err = {
        let mut bad = candidate.clone();
        bad.routes.insert_global(RouteDefinition {
            key: RouteKey::parse("knowledge.embed").unwrap(),
            owner: "platform".into(),
            operation: OperationKind::Embedding,
            targets: vec![RouteTarget {
                deployment_id: "chat_tools".into(),
                enabled: true,
                param_overrides: ParameterOverrides::default(),
            }],
            prompt_binding: None,
            requirements: RouteRequirements::default(),
            params: ParameterOverrides::default(),
            admission: None,
            version: 1,
            tenant_id: None,
        });
        store.build(bad).unwrap_err()
    };
    assert!(matches!(
        err,
        forge_model::SnapshotError::DeploymentOperationMismatch(_)
    ));

    candidate.routes.insert_global(RouteDefinition {
        key: RouteKey::parse("knowledge.embed").unwrap(),
        owner: "platform".into(),
        operation: OperationKind::Embedding,
        targets: vec![RouteTarget {
            deployment_id: "embed".into(),
            enabled: true,
            param_overrides: ParameterOverrides::default(),
        }],
        prompt_binding: None,
        requirements: RouteRequirements {
            embedding_dimensions: Some(1536),
            ..Default::default()
        },
        params: ParameterOverrides::default(),
        admission: None,
        version: 1,
        tenant_id: None,
    });
    let snap = store.build_and_publish(candidate).unwrap();
    let resolved = RouteResolver::resolve(
        &snap,
        &RouteContext {
            route: RouteKey::parse("knowledge.embed").unwrap(),
            request_operation: OperationKind::Embedding,
            tenant_id: None,
            streaming: false,
        },
    )
    .unwrap();
    assert_eq!(resolved.ordered_targets[0].deployment.id, "embed");
}

#[test]
fn invoke_ignores_streaming_capability_stream_requires_it() {
    let store = SnapshotStore::empty();
    let mut candidate = base_candidate();
    candidate.routes.insert_global(RouteDefinition {
        key: RouteKey::parse("support.reply").unwrap(),
        owner: "platform".into(),
        operation: OperationKind::Chat,
        targets: vec![RouteTarget {
            deployment_id: "chat_plain".into(),
            enabled: true,
            param_overrides: ParameterOverrides::default(),
        }],
        prompt_binding: None,
        requirements: RouteRequirements {
            streaming: true,
            ..Default::default()
        },
        params: ParameterOverrides::default(),
        admission: None,
        version: 1,
        tenant_id: None,
    });
    let snap = store.build_and_publish(candidate).unwrap();

    let invoke_ok = RouteResolver::resolve(
        &snap,
        &RouteContext {
            route: RouteKey::parse("support.reply").unwrap(),
            request_operation: OperationKind::Chat,
            tenant_id: None,
            streaming: false,
        },
    );
    assert!(invoke_ok.is_ok());

    let stream_err = RouteResolver::resolve(
        &snap,
        &RouteContext {
            route: RouteKey::parse("support.reply").unwrap(),
            request_operation: OperationKind::Chat,
            tenant_id: None,
            streaming: true,
        },
    )
    .unwrap_err();
    assert!(matches!(stream_err, RouteResolveError::NoEligible(_)));
}

#[test]
fn duplicate_targets_rejected_at_snapshot_build() {
    let store = SnapshotStore::empty();
    let mut candidate = base_candidate();
    candidate.routes.insert_global(RouteDefinition {
        key: RouteKey::parse("support.reply").unwrap(),
        owner: "platform".into(),
        operation: OperationKind::Chat,
        targets: vec![
            RouteTarget {
                deployment_id: "chat_tools".into(),
                enabled: true,
                param_overrides: ParameterOverrides::default(),
            },
            RouteTarget {
                deployment_id: "chat_tools".into(),
                enabled: true,
                param_overrides: ParameterOverrides::default(),
            },
        ],
        prompt_binding: None,
        requirements: RouteRequirements::default(),
        params: ParameterOverrides::default(),
        admission: None,
        version: 1,
        tenant_id: None,
    });
    let err = store.build(candidate).unwrap_err();
    assert!(matches!(
        err,
        forge_model::SnapshotError::DuplicateTarget(_)
    ));
}
