//! AdminPlane referential guards and memory consistency (no Postgres required).

use std::sync::Arc;

use forge_model::{
    EndpointBinding, HttpMethod, ModelDeployment, OperationCapabilities, ParameterOverrides,
    ProviderConnection, ProviderCredential, RateLimitPolicy, RouteDefinition, RouteRequirements,
    RouteTarget, SnapshotStore,
};
use forge_module_ai::AdminPlane;
use forge_module_ai_api::{AdapterId, BillingScheme, OperationKind, RouteKey};
use forge_secret::{credential_vault_ref, MemorySecretStore, SecretStore};

fn plane() -> AdminPlane {
    AdminPlane::new(
        SnapshotStore::empty(),
        Arc::new(MemorySecretStore::default()),
    )
}

fn connection(id: &str) -> ProviderConnection {
    ProviderConnection {
        id: id.into(),
        preset_id: None,
        display_name: id.into(),
        base_url: "https://example.test".into(),
        enabled: true,
    }
}

fn chat_dep(id: &str, connection_id: &str) -> ModelDeployment {
    ModelDeployment {
        id: id.into(),
        alias: id.into(),
        connection_id: connection_id.into(),
        upstream_model: "gpt-test".into(),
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
            output_per_million: 2.0,
            cached_input_per_million: Some(0.5),
        },
        default_params: ParameterOverrides::default(),
        conformance: forge_model::ConformanceState::Passed,
    }
}

fn route(key: &str, deployment_id: &str, admission: Option<&str>) -> RouteDefinition {
    RouteDefinition {
        key: RouteKey::parse(key).unwrap(),
        owner: "platform".into(),
        operation: OperationKind::Chat,
        targets: vec![RouteTarget {
            deployment_id: deployment_id.into(),
            enabled: true,
            param_overrides: ParameterOverrides::default(),
        }],
        prompt_binding: None,
        requirements: RouteRequirements::default(),
        params: ParameterOverrides::default(),
        admission: admission.map(str::to_string),
        budget_policy_id: None,
        version: 1,
        tenant_id: None,
    }
}

#[tokio::test]
async fn delete_rate_limit_rejects_when_route_references() {
    let plane = plane();
    plane.upsert_connection(connection("c1")).await.unwrap();
    plane.upsert_deployment(chat_dep("d1", "c1")).await.unwrap();
    plane
        .upsert_rate_limit(
            "pol1".into(),
            RateLimitPolicy {
                requests_per_minute: Some(10),
                ..RateLimitPolicy::default()
            },
            None,
        )
        .await
        .unwrap();
    plane
        .upsert_route(route("demo.chat", "d1", Some("pol1")))
        .await
        .unwrap();

    let err = plane.delete_rate_limit("pol1").await.unwrap_err();
    assert!(
        err.message().contains("still referenced"),
        "unexpected: {}",
        err.message()
    );
    assert!(
        plane.list_rate_limits().iter().any(|p| p.id == "pol1"),
        "policy must remain after rejected delete"
    );
}

#[tokio::test]
async fn upsert_route_rejects_unknown_admission_without_dirtying() {
    let plane = plane();
    plane.upsert_connection(connection("c1")).await.unwrap();
    plane.upsert_deployment(chat_dep("d1", "c1")).await.unwrap();

    let err = plane
        .upsert_route(route("demo.chat", "d1", Some("missing")))
        .await
        .unwrap_err();
    assert!(
        err.message().contains("unknown admission policy"),
        "unexpected: {}",
        err.message()
    );
    assert!(plane.list_routes().is_empty());
}

#[tokio::test]
async fn upsert_route_rejects_unknown_budget_without_dirtying() {
    let plane = plane();
    plane.upsert_connection(connection("c1")).await.unwrap();
    plane.upsert_deployment(chat_dep("d1", "c1")).await.unwrap();

    let mut bad = route("demo.chat", "d1", None);
    bad.budget_policy_id = Some("missing_budget".into());
    let err = plane.upsert_route(bad).await.unwrap_err();
    assert!(
        err.message().contains("unknown budget policy"),
        "unexpected: {}",
        err.message()
    );
    assert!(plane.list_routes().is_empty());
}

#[tokio::test]
async fn delete_deployment_rejects_when_route_references() {
    let plane = plane();
    plane.upsert_connection(connection("c1")).await.unwrap();
    plane.upsert_deployment(chat_dep("d1", "c1")).await.unwrap();
    plane
        .upsert_route(route("demo.chat", "d1", None))
        .await
        .unwrap();

    let err = plane.delete_deployment("d1").await.unwrap_err();
    assert!(
        err.message().contains("still referenced"),
        "unexpected: {}",
        err.message()
    );
    assert_eq!(plane.list_deployments().len(), 1);
}

#[tokio::test]
async fn failed_republish_rolls_back_memory() {
    let plane = plane();
    plane.upsert_connection(connection("c1")).await.unwrap();
    plane.upsert_deployment(chat_dep("d1", "c1")).await.unwrap();

    // Empty targets pass AdminPlane pre-checks but fail snapshot validation on
    // republish — memory must roll back so the bad route never sticks.
    let bad = RouteDefinition {
        key: RouteKey::parse("demo.empty").unwrap(),
        owner: "platform".into(),
        operation: OperationKind::Chat,
        targets: vec![],
        prompt_binding: None,
        requirements: RouteRequirements::default(),
        params: ParameterOverrides::default(),
        admission: None,
        budget_policy_id: None,
        version: 1,
        tenant_id: None,
    };
    let err = plane.upsert_route(bad).await.unwrap_err();
    assert!(
        err.message().contains("target") || err.message().contains("Empty"),
        "unexpected: {}",
        err.message()
    );
    assert!(
        plane.list_routes().is_empty(),
        "failed republish must restore prior memory"
    );
}

#[tokio::test]
async fn upsert_route_rejects_unknown_deployment_without_dirtying() {
    let plane = plane();
    plane.upsert_connection(connection("c1")).await.unwrap();

    let err = plane
        .upsert_route(route("demo.chat", "missing-dep", None))
        .await
        .unwrap_err();
    assert!(
        err.message().contains("unknown deployment"),
        "unexpected: {}",
        err.message()
    );
    assert!(plane.list_routes().is_empty());
    assert_eq!(plane.list_connections().len(), 1);
}

#[tokio::test]
async fn upsert_connection_rejects_loopback_without_persisting() {
    let plane = plane();
    let mut bad = connection("evil");
    bad.base_url = "http://127.0.0.1:8080".into();
    let err = plane.upsert_connection(bad).await.unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_REQUEST");
    assert!(plane.list_connections().is_empty());

    let mut hex = connection("hex");
    hex.base_url = "http://0x7f000001".into();
    assert!(plane.upsert_connection(hex).await.is_err());
    assert!(plane.list_connections().is_empty());
}

#[tokio::test]
async fn delete_credential_removes_vault_secret() {
    let secrets = Arc::new(MemorySecretStore::default());
    let plane = AdminPlane::new(
        SnapshotStore::empty(),
        Arc::clone(&secrets) as Arc<dyn SecretStore>,
    );
    plane.upsert_connection(connection("c1")).await.unwrap();
    let cred_id = "cred_1";
    plane
        .upsert_credential(
            ProviderCredential {
                id: cred_id.into(),
                connection_id: "c1".into(),
                label: "primary".into(),
                secret_ref: credential_vault_ref("ignored-client-path"),
                priority: 1,
                weight: 1,
                enabled: true,
                limits: Default::default(),
            },
            Some("sk-old-secret".into()),
        )
        .await
        .unwrap();
    let vault_ref = credential_vault_ref(cred_id);
    assert!(secrets.resolve(&vault_ref).await.is_ok());

    plane.delete_credential("c1", cred_id).await.unwrap();
    assert!(secrets.resolve(&vault_ref).await.is_err());

    // Recreate same id without a secret value must fail — old vault entry is gone.
    let err = plane
        .upsert_credential(
            ProviderCredential {
                id: cred_id.into(),
                connection_id: "c1".into(),
                label: "primary".into(),
                secret_ref: credential_vault_ref(cred_id),
                priority: 1,
                weight: 1,
                enabled: true,
                limits: Default::default(),
            },
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), "AI_CREDENTIAL_MISSING");
}
