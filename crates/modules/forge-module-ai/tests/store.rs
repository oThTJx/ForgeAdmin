//! AI control-plane store coverage.
//!
//! Postgres cases soft-skip without `FORGE_DATABASE_URL` when built with `--features postgres`.

#[test]
fn migration_fragments_are_namespaced() {
    let fragments = forge_module_ai::migration_fragments();
    assert_eq!(fragments.len(), 2);
    assert!(!forge_module_ai::schema_mentions_legacy_policy());
}

#[cfg(feature = "postgres")]
mod postgres {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use forge_data_postgres::PgDatabase;
    use forge_model::{
        AttemptRecord, BudgetLedger, BudgetPolicyRecord, BudgetRequest, CredentialLimits,
        EndpointBinding, HttpMethod, InvocationFinish, InvocationStart, MediaJobSink,
        ModelDeployment, OperationCapabilities, ParameterOverrides, PromptSnapshot,
        ProviderConnection, ProviderCredential, RateLimitPolicy, RouteDefinition,
        RouteRequirements, RouteTarget, SnapshotStore,
    };
    use forge_module_ai::{ControlPlaneStore, PgBudgetLedger, PgInvocationSink, PgMediaJobSink};
    use forge_module_ai_api::{
        AdapterId, BillingComponent, BillingScheme, MediaJobHandle, MediaJobState, MediaJobStatus,
        OperationKind, RouteKey,
    };
    use forge_secret::{credential_vault_ref, SecretRef};
    use serde_json::json;

    fn unique_suffix() -> String {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        format!("{ms}-{n}")
    }

    async fn open() -> Option<(PgDatabase, ControlPlaneStore)> {
        let Ok(url) = std::env::var("FORGE_DATABASE_URL") else {
            eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
            return None;
        };
        if url.trim().is_empty() {
            eprintln!("FORGE_DATABASE_URL empty — explicit Postgres skip");
            return None;
        }
        let db = PgDatabase::connect(&url).await.expect("connect");
        let store = ControlPlaneStore::new(db.clone());
        store.ensure_schema().await.expect("schema");
        Some((db, store))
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

    #[tokio::test]
    async fn optimistic_versions_reject_stale_writes() {
        let Some((_db, store)) = open().await else {
            return;
        };
        let suffix = unique_suffix();
        let id = format!("conn-{suffix}");
        let conn = ProviderConnection {
            id: id.clone(),
            preset_id: None,
            display_name: "Test".into(),
            base_url: "https://example.test".into(),
            enabled: true,
        };
        store.upsert_connection(&conn, None).await.unwrap();
        store
            .upsert_connection(&conn, Some(1))
            .await
            .expect("v1->v2");
        let err = store
            .upsert_connection(&conn, Some(1))
            .await
            .expect_err("stale");
        assert!(err.message().contains("optimistic") || err.message().contains("version"));

        store
            .upsert_rate_limit_policy(
                &format!("rl-{suffix}"),
                &RateLimitPolicy {
                    max_concurrency: Some(2),
                    ..RateLimitPolicy::default()
                },
                None,
            )
            .await
            .unwrap();
        let err = store
            .upsert_rate_limit_policy(
                &format!("rl-{suffix}"),
                &RateLimitPolicy::default(),
                Some(99),
            )
            .await
            .expect_err("stale rate");
        assert!(err.message().contains("optimistic") || err.message().contains("version"));

        let budget = BudgetPolicyRecord {
            id: format!("bp-{suffix}"),
            version: 1,
            tenant_id: Some("t1".into()),
            route: None,
            budget_micros: 1000,
            alert_threshold_bps: None,
        };
        store.upsert_budget_policy(&budget, None).await.unwrap();
        let err = store
            .upsert_budget_policy(&budget, Some(7))
            .await
            .expect_err("stale budget");
        assert!(err.message().contains("optimistic") || err.message().contains("version"));
    }

    #[tokio::test]
    async fn duplicate_credential_labels_rejected() {
        let Some((_db, store)) = open().await else {
            return;
        };
        let suffix = unique_suffix();
        let conn_id = format!("c-{suffix}");
        store
            .upsert_connection(
                &ProviderConnection {
                    id: conn_id.clone(),
                    preset_id: None,
                    display_name: "C".into(),
                    base_url: "https://example.test".into(),
                    enabled: true,
                },
                None,
            )
            .await
            .unwrap();
        let secret = credential_vault_ref("a");
        store
            .upsert_credential(
                &ProviderCredential {
                    id: format!("cred-a-{suffix}"),
                    connection_id: conn_id.clone(),
                    label: "primary".into(),
                    secret_ref: secret.clone(),
                    priority: 1,
                    weight: 1,
                    enabled: true,
                    limits: CredentialLimits::default(),
                },
                None,
            )
            .await
            .unwrap();
        let err = store
            .upsert_credential(
                &ProviderCredential {
                    id: format!("cred-b-{suffix}"),
                    connection_id: conn_id,
                    label: "primary".into(),
                    secret_ref: SecretRef::env("OTHER"),
                    priority: 1,
                    weight: 1,
                    enabled: true,
                    limits: CredentialLimits::default(),
                },
                None,
            )
            .await
            .expect_err("dup label");
        assert!(err.message().contains("duplicate"));
    }

    #[tokio::test]
    async fn published_prompts_are_immutable() {
        let Some((_db, store)) = open().await else {
            return;
        };
        let suffix = unique_suffix();
        let key = format!("prompt.{suffix}");
        store
            .insert_prompt_version(
                &key,
                "platform",
                "v1",
                "draft",
                json!([{"role":"system","content":"hi"}]),
                "hash1",
                "tester",
            )
            .await
            .unwrap();
        store.publish_prompt_version(&key, "v1").await.unwrap();
        let err = store
            .update_prompt_version_messages(&key, "v1", json!([]))
            .await
            .expect_err("immutable");
        assert!(err.message().contains("immutable"));
    }

    #[tokio::test]
    async fn invocation_and_attempts_commit_atomically() {
        let Some((db, _store)) = open().await else {
            return;
        };
        let sink = PgInvocationSink::new(db);
        let suffix = unique_suffix();
        let inv = format!("inv-{suffix}");
        let start = InvocationStart {
            invocation_id: inv.clone(),
            request_id: "r1".into(),
            route: RouteKey::parse("platform.chat").unwrap(),
            operation: OperationKind::Chat,
            control_plane_version: 3,
            route_version: 1,
            prompt_snapshot: PromptSnapshot {
                key: None,
                version: None,
                content_hash: None,
            },
            tenant_id: Some("t1".into()),
        };
        let attempts = vec![AttemptRecord {
            invocation_id: inv.clone(),
            attempt_index: 0,
            deployment_id: "d1".into(),
            credential_id: Some("k1".into()),
            admission_scope: "credential:k1".into(),
            admission_decision: "allowed".into(),
            rate_delayed_ms: 0,
            status: "ok".into(),
            error_code: None,
            latency_ms: 12,
            outcome_unknown: false,
        }];
        let finish = InvocationFinish {
            invocation_id: inv.clone(),
            status: "completed".into(),
            error_code: None,
            cost_micros: 42,
            finish_reason: Some("stop".into()),
        };
        sink.commit_invocation_atomic(start, attempts, finish)
            .await
            .unwrap();
        assert_eq!(sink.attempt_count(&inv).await.unwrap(), 1);
    }

    #[tokio::test]
    async fn candidate_snapshot_publish_increments_version() {
        let Some((_db, store)) = open().await else {
            return;
        };
        let suffix = unique_suffix();
        let conn_id = format!("pub-c-{suffix}");
        let dep_id = format!("pub-d-{suffix}");
        store
            .upsert_connection(
                &ProviderConnection {
                    id: conn_id.clone(),
                    preset_id: None,
                    display_name: "Pub".into(),
                    base_url: "https://example.test".into(),
                    enabled: true,
                },
                None,
            )
            .await
            .unwrap();
        store
            .upsert_deployment(&chat_dep(&dep_id, &conn_id), None)
            .await
            .unwrap();
        store
            .upsert_route(
                &RouteDefinition {
                    key: RouteKey::parse(&format!("demo.route.{suffix}")).unwrap(),
                    owner: "platform".into(),
                    operation: OperationKind::Chat,
                    targets: vec![RouteTarget {
                        deployment_id: dep_id,
                        enabled: true,
                        param_overrides: ParameterOverrides::default(),
                    }],
                    prompt_binding: None,
                    requirements: RouteRequirements::default(),
                    params: ParameterOverrides::default(),
                    admission: None,
                    budget_policy_id: None,
                    version: 1,
                    tenant_id: None,
                },
                None,
            )
            .await
            .unwrap();

        let live = SnapshotStore::empty();
        let candidate = store.load_candidate().await.unwrap();
        let v1 = store.publish_candidate(&live, candidate).await.unwrap();
        assert!(v1 >= 1);
        let candidate = store.load_candidate().await.unwrap();
        let v2 = store.publish_candidate(&live, candidate).await.unwrap();
        assert_eq!(v2, v1 + 1);
    }

    #[tokio::test]
    async fn shared_budget_ledger_cannot_over_reserve() {
        let Some((db, _store)) = open().await else {
            return;
        };
        let ledger = PgBudgetLedger::new(db);
        let suffix = unique_suffix();
        let tenant = format!("tenant-{suffix}");
        ledger.ensure_tenant_window(&tenant, 1_000).await.unwrap();
        let a = ledger
            .reserve(&BudgetRequest {
                tenant_id: tenant.clone(),
                budget_micros: 1_000,
                reserve_micros: 700,
            })
            .unwrap();
        let err = ledger
            .reserve(&BudgetRequest {
                tenant_id: tenant.clone(),
                budget_micros: 1_000,
                reserve_micros: 400,
            })
            .expect_err("over");
        assert_eq!(err.code(), "AI_BUDGET_EXCEEDED");
        ledger.commit(a, 500);
        assert_eq!(ledger.spent_micros(&tenant), 500);
    }

    #[tokio::test]
    async fn billing_scheme_round_trips_without_lossy_json() {
        let Some((_db, store)) = open().await else {
            return;
        };
        let suffix = unique_suffix();
        let conn_id = format!("bill-c-{suffix}");
        let dep_id = format!("bill-d-{suffix}");
        store
            .upsert_connection(
                &ProviderConnection {
                    id: conn_id.clone(),
                    preset_id: None,
                    display_name: "Bill".into(),
                    base_url: "https://example.test".into(),
                    enabled: true,
                },
                None,
            )
            .await
            .unwrap();
        let mut dep = chat_dep(&dep_id, &conn_id);
        dep.billing = BillingScheme::Hybrid(vec![
            BillingComponent::Tokens {
                input_per_million: 1.25,
                output_per_million: 2.5,
            },
            BillingComponent::PerImage {
                price_per_image: 0.04,
            },
        ]);
        store.upsert_deployment(&dep, None).await.unwrap();
        let loaded = store.load_deployment_billing(&dep_id).await.unwrap();
        assert_eq!(loaded, dep.billing);
    }

    #[tokio::test]
    async fn media_job_persists_and_stays_tenant_bound() {
        let Some((db, _store)) = open().await else {
            return;
        };
        let sink = PgMediaJobSink::new(db);
        let suffix = unique_suffix();
        let handle = MediaJobHandle {
            invocation_id: format!("inv-{suffix}"),
            job_id: format!("job-{suffix}"),
            tenant_id: Some("tenant_a".into()),
            route: RouteKey::parse("media.render").unwrap(),
        };
        sink.create(MediaJobState {
            handle: handle.clone(),
            status: MediaJobStatus::Accepted,
            output: None,
            error_code: None,
        })
        .unwrap();
        let got = sink.get(&handle).unwrap();
        assert_eq!(got.handle.tenant_id.as_deref(), Some("tenant_a"));
        let foreign = MediaJobHandle {
            tenant_id: Some("tenant_b".into()),
            ..handle
        };
        let err = sink.get(&foreign).expect_err("foreign");
        assert_eq!(err.code(), "AI_INVALID_REQUEST");
    }

    #[tokio::test]
    async fn tenant_scoped_routes_are_isolated_in_candidate() {
        let Some((_db, store)) = open().await else {
            return;
        };
        let suffix = unique_suffix();
        let conn_id = format!("tr-c-{suffix}");
        let dep_id = format!("tr-d-{suffix}");
        store
            .upsert_connection(
                &ProviderConnection {
                    id: conn_id.clone(),
                    preset_id: None,
                    display_name: "T".into(),
                    base_url: "https://example.test".into(),
                    enabled: true,
                },
                None,
            )
            .await
            .unwrap();
        store
            .upsert_deployment(&chat_dep(&dep_id, &conn_id), None)
            .await
            .unwrap();
        let key = format!("tenant.route.{suffix}");
        let mut global = RouteDefinition {
            key: RouteKey::parse(&key).unwrap(),
            owner: "platform".into(),
            operation: OperationKind::Chat,
            targets: vec![RouteTarget {
                deployment_id: dep_id.clone(),
                enabled: true,
                param_overrides: ParameterOverrides::default(),
            }],
            prompt_binding: None,
            requirements: RouteRequirements::default(),
            params: ParameterOverrides::default(),
            admission: None,
            budget_policy_id: None,
            version: 1,
            tenant_id: None,
        };
        store.upsert_route(&global, None).await.unwrap();
        global.tenant_id = Some("tenant_x".into());
        global.version = 2;
        store.upsert_route(&global, None).await.unwrap();

        let candidate = store.load_candidate().await.unwrap();
        assert!(candidate.routes.global.contains_key(&key));
        assert!(candidate
            .routes
            .by_tenant
            .get("tenant_x")
            .and_then(|m| m.get(&key))
            .is_some());
    }
}
