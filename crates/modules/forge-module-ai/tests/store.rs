//! AI control-plane store coverage.
//!
//! Postgres cases soft-skip without `FORGE_DATABASE_URL` when built with `--features postgres`.

#[test]
fn migration_fragments_are_namespaced() {
    use forge_admin_runtime::MigrationContribution;
    use forge_module_ai::MODULE_ID;

    let contribution =
        MigrationContribution::from_fragments(MODULE_ID, forge_module_ai::migration_fragments());
    let fragments = &contribution.fragments;
    assert_eq!(
        fragments
            .iter()
            .map(|f| f.local_version)
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert!(fragments.iter().all(|f| f.module_id == MODULE_ID));
    assert_eq!(fragments[0].name, "schema-baseline");
    assert_eq!(fragments[1].name, "usage-ledger-columns");
    assert_eq!(fragments[2].name, "invocation-usage-indexes");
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
        // RouteKey segments allow [a-z0-9_] only — no hyphens.
        format!("t{ms}_{n}")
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
            input_tokens: 10,
            output_tokens: 5,
            media_units: 0,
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

    #[tokio::test(flavor = "multi_thread")]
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

    fn utc_day_yyyy_mm_dd(days_from_epoch: i64) -> String {
        let z = days_from_epoch + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = if m <= 2 { y + 1 } else { y };
        format!("{y:04}-{m:02}-{d:02}")
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn usage_rollup_idempotent_and_list_merges_route_bucket() {
        let Some((db, store)) = open().await else {
            return;
        };
        let sink = PgInvocationSink::new(db.clone());
        let suffix = unique_suffix();
        let route = format!("usage.route.{suffix}");
        let route_key = RouteKey::parse(&route).unwrap();
        let dep_id = format!("usage-d-{suffix}");
        let conn_id = format!("usage-c-{suffix}");
        store
            .upsert_connection(
                &ProviderConnection {
                    id: conn_id.clone(),
                    preset_id: None,
                    display_name: "Usage".into(),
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

        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let two_days_ago_ms = now_ms - 2 * 86_400_000;
        let today_secs = now_ms / 1000;
        let through_day = utc_day_yyyy_mm_dd(today_secs.div_euclid(86_400) - 1);

        let inv_closed = format!("inv-closed-{suffix}");
        sink.commit_invocation_atomic(
            InvocationStart {
                invocation_id: inv_closed.clone(),
                request_id: "r-closed".into(),
                route: route_key.clone(),
                operation: OperationKind::Chat,
                control_plane_version: 1,
                route_version: 1,
                prompt_snapshot: PromptSnapshot {
                    key: None,
                    version: None,
                    content_hash: None,
                },
                tenant_id: Some("t-usage".into()),
            },
            vec![
                AttemptRecord {
                    invocation_id: inv_closed.clone(),
                    attempt_index: 0,
                    deployment_id: format!("fail-{suffix}"),
                    credential_id: Some("k0".into()),
                    admission_scope: "credential:k0".into(),
                    admission_decision: "allowed".into(),
                    rate_delayed_ms: 0,
                    status: "error".into(),
                    error_code: Some("AI_UPSTREAM".into()),
                    latency_ms: 1,
                    outcome_unknown: false,
                },
                AttemptRecord {
                    invocation_id: inv_closed.clone(),
                    attempt_index: 1,
                    deployment_id: dep_id.clone(),
                    credential_id: Some("k1".into()),
                    admission_scope: "credential:k1".into(),
                    admission_decision: "allowed".into(),
                    rate_delayed_ms: 0,
                    status: "ok".into(),
                    error_code: None,
                    latency_ms: 5,
                    outcome_unknown: false,
                },
            ],
            InvocationFinish {
                invocation_id: inv_closed.clone(),
                status: "completed".into(),
                error_code: None,
                cost_micros: 10,
                input_tokens: 3,
                output_tokens: 2,
                media_units: 0,
                finish_reason: Some("stop".into()),
            },
        )
        .await
        .unwrap();
        sqlx::query("UPDATE forge_ai_invocation SET created_at_unix_ms=$2 WHERE invocation_id=$1")
            .bind(&inv_closed)
            .bind(two_days_ago_ms)
            .execute(db.pool())
            .await
            .unwrap();

        // No-attempt failure must still roll up under empty deployment_id.
        let inv_no_attempt = format!("inv-none-{suffix}");
        sink.commit_invocation_atomic(
            InvocationStart {
                invocation_id: inv_no_attempt.clone(),
                request_id: "r-none".into(),
                route: route_key.clone(),
                operation: OperationKind::Chat,
                control_plane_version: 1,
                route_version: 1,
                prompt_snapshot: PromptSnapshot {
                    key: None,
                    version: None,
                    content_hash: None,
                },
                tenant_id: Some("t-usage".into()),
            },
            vec![],
            InvocationFinish {
                invocation_id: inv_no_attempt.clone(),
                status: "failed".into(),
                error_code: Some("AI_NO_CREDENTIAL".into()),
                cost_micros: 0,
                input_tokens: 0,
                output_tokens: 0,
                media_units: 0,
                finish_reason: None,
            },
        )
        .await
        .unwrap();
        sqlx::query("UPDATE forge_ai_invocation SET created_at_unix_ms=$2 WHERE invocation_id=$1")
            .bind(&inv_no_attempt)
            .bind(two_days_ago_ms)
            .execute(db.pool())
            .await
            .unwrap();

        let inv_today = format!("inv-today-{suffix}");
        sink.commit_invocation_atomic(
            InvocationStart {
                invocation_id: inv_today.clone(),
                request_id: "r-today".into(),
                route: route_key,
                operation: OperationKind::Chat,
                control_plane_version: 1,
                route_version: 1,
                prompt_snapshot: PromptSnapshot {
                    key: None,
                    version: None,
                    content_hash: None,
                },
                tenant_id: Some("t-usage".into()),
            },
            vec![AttemptRecord {
                invocation_id: inv_today.clone(),
                attempt_index: 0,
                deployment_id: dep_id,
                credential_id: Some("k1".into()),
                admission_scope: "credential:k1".into(),
                admission_decision: "allowed".into(),
                rate_delayed_ms: 0,
                status: "ok".into(),
                error_code: None,
                latency_ms: 4,
                outcome_unknown: false,
            }],
            InvocationFinish {
                invocation_id: inv_today,
                status: "completed".into(),
                error_code: None,
                cost_micros: 7,
                input_tokens: 1,
                output_tokens: 1,
                media_units: 0,
                finish_reason: Some("stop".into()),
            },
        )
        .await
        .unwrap();

        let first = store.rollup_usage_daily(&through_day).await.unwrap();
        let second = store.rollup_usage_daily(&through_day).await.unwrap();
        assert!(first >= 1, "first rollup should write closed-day rows");
        assert_eq!(
            first, second,
            "rollup must be idempotent for the same through_day"
        );

        let attributed: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM forge_ai_usage_daily
             WHERE route=$1 AND deployment_id=$2 AND day <= $3::date",
        )
        .bind(&route)
        .bind(format!("usage-d-{suffix}"))
        .bind(&through_day)
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(
            attributed.0, 1,
            "fallback success should attribute to the successful deployment"
        );
        let orphan: (i64,) = sqlx::query_as(
            "SELECT COALESCE(SUM(invocations),0)::bigint FROM forge_ai_usage_daily
             WHERE route=$1 AND deployment_id='' AND day <= $2::date",
        )
        .bind(&route)
        .bind(&through_day)
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert!(orphan.0 >= 1, "no-attempt failures must roll up");

        let (items, source) = store
            .list_usage(Some(&route), Some("t-usage"), "route", None, None)
            .await
            .unwrap();
        let matching: Vec<_> = items
            .iter()
            .filter(|row| row.bucket.as_deref() == Some(route.as_str()))
            .collect();
        assert_eq!(
            matching.len(),
            1,
            "route group_by must merge closed+live into one bucket; source={source:?} items={items:?}"
        );
        let invs = matching[0].invocations;
        assert!(
            invs >= 3,
            "expected closed(2)+today(1) invocations; got {invs}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cost_windows_errors_and_budget_alerts_are_explicit() {
        let Some((db, store)) = open().await else {
            return;
        };
        let suffix = unique_suffix();
        let route = format!("cw.chat_{suffix}");
        let route_key = RouteKey::parse(&route).unwrap();
        let conn_id = format!("cw-c-{suffix}");
        let dep_id = format!("cw-d-{suffix}");
        let tenant = format!("cw-t-{suffix}");
        let policy_id = format!("cw-bp-{suffix}");
        let sink = PgInvocationSink::new(db.clone());

        store
            .upsert_connection(
                &ProviderConnection {
                    id: conn_id.clone(),
                    preset_id: None,
                    display_name: "CW".into(),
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
            .upsert_budget_policy(
                &BudgetPolicyRecord {
                    id: policy_id.clone(),
                    version: 1,
                    tenant_id: Some(tenant.clone()),
                    route: None,
                    budget_micros: 1_000,
                    alert_threshold_bps: Some(5_000),
                },
                None,
            )
            .await
            .unwrap();

        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let two_days_ago_ms = now_ms - 2 * 86_400_000;

        // Closed-day failure must count via explicit status, not "not success".
        let inv_fail = format!("cw-fail-{suffix}");
        sink.commit_invocation_atomic(
            InvocationStart {
                invocation_id: inv_fail.clone(),
                request_id: "cw-r-fail".into(),
                route: route_key.clone(),
                operation: OperationKind::Chat,
                control_plane_version: 1,
                route_version: 1,
                prompt_snapshot: PromptSnapshot {
                    key: None,
                    version: None,
                    content_hash: None,
                },
                tenant_id: Some(tenant.clone()),
            },
            vec![],
            InvocationFinish {
                invocation_id: inv_fail.clone(),
                status: "failed".into(),
                error_code: Some("AI_UPSTREAM".into()),
                cost_micros: 0,
                input_tokens: 0,
                output_tokens: 0,
                media_units: 0,
                finish_reason: None,
            },
        )
        .await
        .unwrap();
        sqlx::query("UPDATE forge_ai_invocation SET created_at_unix_ms=$2 WHERE invocation_id=$1")
            .bind(&inv_fail)
            .bind(two_days_ago_ms)
            .execute(db.pool())
            .await
            .unwrap();

        // Multi-attempt success: reported latency must come from the ok attempt.
        let inv_ok = format!("cw-ok-{suffix}");
        sink.commit_invocation_atomic(
            InvocationStart {
                invocation_id: inv_ok.clone(),
                request_id: "cw-r-ok".into(),
                route: route_key,
                operation: OperationKind::Chat,
                control_plane_version: 1,
                route_version: 1,
                prompt_snapshot: PromptSnapshot {
                    key: None,
                    version: None,
                    content_hash: None,
                },
                tenant_id: Some(tenant.clone()),
            },
            vec![
                AttemptRecord {
                    invocation_id: inv_ok.clone(),
                    attempt_index: 0,
                    deployment_id: format!("fail-{suffix}"),
                    credential_id: Some("k0".into()),
                    admission_scope: "credential:k0".into(),
                    admission_decision: "allowed".into(),
                    rate_delayed_ms: 0,
                    status: "error".into(),
                    error_code: Some("AI_UPSTREAM".into()),
                    latency_ms: 99,
                    outcome_unknown: false,
                },
                AttemptRecord {
                    invocation_id: inv_ok.clone(),
                    attempt_index: 1,
                    deployment_id: dep_id,
                    credential_id: Some("k1".into()),
                    admission_scope: "credential:k1".into(),
                    admission_decision: "allowed".into(),
                    rate_delayed_ms: 0,
                    status: "ok".into(),
                    error_code: None,
                    latency_ms: 12,
                    outcome_unknown: false,
                },
            ],
            InvocationFinish {
                invocation_id: inv_ok.clone(),
                status: "completed".into(),
                error_code: None,
                cost_micros: 40,
                input_tokens: 2,
                output_tokens: 1,
                media_units: 0,
                finish_reason: Some("stop".into()),
            },
        )
        .await
        .unwrap();

        // Seed window spend above the policy threshold (50%).
        sqlx::query(
            r#"INSERT INTO forge_ai_budget_window (tenant_id, budget_micros, spent_micros, reserved_micros, updated_at_unix_ms)
               VALUES ($1, 1000, 600, 0, $2)
               ON CONFLICT (tenant_id) DO UPDATE
               SET spent_micros=EXCLUDED.spent_micros,
                   reserved_micros=EXCLUDED.reserved_micros,
                   budget_micros=EXCLUDED.budget_micros,
                   updated_at_unix_ms=EXCLUDED.updated_at_unix_ms"#,
        )
        .bind(&tenant)
        .bind(now_ms)
        .execute(db.pool())
        .await
        .unwrap();

        let windows = store.cost_windows().await.unwrap();
        let d30_errors = windows.d30.errors;
        assert!(
            d30_errors >= 1,
            "failed status must contribute to cost_windows errors; got {windows:?}"
        );

        let (listed, total) = store
            .list_invocations(Some(&route), Some(&tenant), None, None, None, 10, 0)
            .await
            .unwrap();
        assert!(total >= 1, "filtered list must report a total count");
        let ok_row = listed
            .iter()
            .find(|row| row.id == inv_ok)
            .expect("ok invocation");
        assert_eq!(
            ok_row.latency_ms,
            Some(12),
            "latency must prefer successful attempt, not the failed 99ms attempt"
        );

        let budgets = store.list_budget_windows().await.unwrap();
        let hit = budgets
            .iter()
            .find(|row| row.policy_id == policy_id)
            .expect("policy row");
        assert!(hit.alert_hit);
        assert_eq!(hit.alert_threshold_bps, Some(5_000));

        // Policy without threshold must never invent an 80% alert.
        let quiet_id = format!("cw-quiet-{suffix}");
        store
            .upsert_budget_policy(
                &BudgetPolicyRecord {
                    id: quiet_id.clone(),
                    version: 1,
                    tenant_id: Some(format!("cw-quiet-{suffix}")),
                    route: None,
                    budget_micros: 100,
                    alert_threshold_bps: None,
                },
                None,
            )
            .await
            .unwrap();
        sqlx::query(
            r#"INSERT INTO forge_ai_budget_window (tenant_id, budget_micros, spent_micros, reserved_micros, updated_at_unix_ms)
               VALUES ($1, 100, 90, 0, $2)
               ON CONFLICT (tenant_id) DO UPDATE
               SET spent_micros=EXCLUDED.spent_micros,
                   reserved_micros=EXCLUDED.reserved_micros,
                   budget_micros=EXCLUDED.budget_micros,
                   updated_at_unix_ms=EXCLUDED.updated_at_unix_ms"#,
        )
        .bind(format!("cw-quiet-{suffix}"))
        .bind(now_ms)
        .execute(db.pool())
        .await
        .unwrap();
        let budgets = store.list_budget_windows().await.unwrap();
        let quiet = budgets
            .iter()
            .find(|row| row.policy_id == quiet_id)
            .expect("quiet policy");
        assert_eq!(
            quiet.alert_hit, false,
            "no threshold => no alert_hit even at 90% spend"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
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
