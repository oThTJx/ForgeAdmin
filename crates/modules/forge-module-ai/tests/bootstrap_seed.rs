use forge_module_ai::AiBootstrapSeed;

#[test]
fn default_seed_has_no_secret_material() {
    let seed = AiBootstrapSeed::default_seed();
    assert_eq!(seed.id, "default");
    assert_eq!(seed.version, 1);
    assert!(!seed.contains_secret_material());
    assert!(!seed.connections.is_empty());
    assert!(!seed.deployments.is_empty());
    assert!(!seed.routes.is_empty());
}

#[test]
fn schema_does_not_mention_legacy_policy_table() {
    assert!(!forge_module_ai::schema_mentions_legacy_policy());
    assert!(!forge_module_ai::SCHEMA_SQL.contains("forge_ai_policy"));
}

#[test]
fn seed_candidate_validates() {
    let seed = AiBootstrapSeed::default_seed();
    let candidate = seed.to_candidate().expect("candidate");
    let store = forge_model::SnapshotStore::empty();
    store.build(candidate).expect("validate + build");
}

#[cfg(feature = "postgres")]
mod postgres {
    use super::*;
    use forge_data_postgres::PgDatabase;
    use forge_model::SnapshotStore;
    use forge_module_ai::{apply_if_control_plane_empty, ControlPlaneStore};

    #[tokio::test]
    async fn bootstrap_applies_only_when_empty_and_is_idempotent() {
        let Ok(url) = std::env::var("FORGE_DATABASE_URL") else {
            eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
            return;
        };
        if url.trim().is_empty() {
            return;
        }
        let db = PgDatabase::connect(&url).await.expect("connect");
        let store = ControlPlaneStore::new(db.clone());
        store.ensure_schema().await.expect("schema");
        sqlx::raw_sql(
            r#"TRUNCATE forge_ai_route_target, forge_ai_route, forge_ai_prompt_version,
                       forge_ai_prompt, forge_ai_model_deployment, forge_ai_provider_credential,
                       forge_ai_provider_connection, forge_ai_rate_limit_policy,
                       forge_ai_budget_policy, forge_ai_control_plane_meta,
                       forge_ai_attempt, forge_ai_invocation, forge_ai_media_job,
                       forge_ai_budget_reservation, forge_ai_budget_window
               RESTART IDENTITY CASCADE"#,
        )
        .execute(db.pool())
        .await
        .expect("truncate");

        let live = SnapshotStore::empty();
        let seed = AiBootstrapSeed::default_seed();
        let first = apply_if_control_plane_empty(&store, &live, &seed)
            .await
            .expect("apply");
        assert!(first.applied, "{first:?}");

        let second = apply_if_control_plane_empty(&store, &live, &seed)
            .await
            .expect("reapply");
        assert!(!second.applied);
        assert_eq!(second.reason, "control plane not empty");
    }
}
