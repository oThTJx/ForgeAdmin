#![cfg(feature = "postgres")]

//! Soft-skip without `FORGE_DATABASE_URL`.

use forge_assistant::{
    AssistantAgentStore, AssistantRunEvent, AssistantRunEventKind, AssistantThread, Audience,
    PgAssistantAgentStore, ASSISTANT_AGENT_SCHEMA_SQL,
};
use forge_contracts::agent::AgentRunState;
use forge_contracts::capability::TenantScope;
use forge_data::{Executor, Statement};
use forge_data_postgres::PgDatabase;

async fn connect() -> Option<PgDatabase> {
    let Ok(url) = std::env::var("FORGE_DATABASE_URL") else {
        eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
        return None;
    };
    if url.trim().is_empty() {
        eprintln!("FORGE_DATABASE_URL empty — explicit Postgres skip");
        return None;
    }
    Some(PgDatabase::connect(&url).await.expect("connect"))
}

async fn ensure_schema(db: &PgDatabase) {
    // Agent runs table is required by ASSISTANT_AGENT_SCHEMA_SQL ALTER.
    db.execute(Statement::new(
        r#"
        CREATE TABLE IF NOT EXISTS forge_agent_runs (
            run_id TEXT PRIMARY KEY,
            conversation_id TEXT NOT NULL,
            version BIGINT NOT NULL DEFAULT 1,
            status TEXT NOT NULL,
            envelope JSONB NOT NULL,
            tenant_id TEXT,
            scope_key TEXT NOT NULL DEFAULT 'single-tenant',
            actor_user_id TEXT NOT NULL DEFAULT '',
            updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        )
        "#,
        Vec::new(),
    ))
    .await
    .expect("forge_agent_runs");
    for statement in ASSISTANT_AGENT_SCHEMA_SQL
        .split(';')
        .map(str::trim)
        .filter(|sql| !sql.is_empty())
    {
        db.execute(Statement::new(statement, Vec::new()))
            .await
            .unwrap_or_else(|e| panic!("schema `{statement}`: {e}"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn pg_thread_run_event_round_trip() {
    let Some(db) = connect().await else {
        return;
    };
    ensure_schema(&db).await;
    let store = PgAssistantAgentStore::new(&db);
    let scope = TenantScope::SingleTenant.scope_key();
    let conversation = format!("pg-conv-{}", uuid::Uuid::new_v4());

    let mut thread = store
        .upsert_thread(AssistantThread {
            conversation_id: conversation.clone(),
            actor_user_id: "u-pg".into(),
            tenant: TenantScope::SingleTenant,
            scope_key: scope.clone(),
            audience: Audience::Operator,
            summary: String::new(),
            active_run_id: None,
            version: 1,
        })
        .await
        .expect("upsert");

    let run_id = format!("pg-run-{}", uuid::Uuid::new_v4());
    store
        .claim_active_run(&mut thread, &run_id, 1)
        .await
        .expect("claim");
    assert_eq!(thread.active_run_id.as_deref(), Some(run_id.as_str()));

    let state = AgentRunState::new(run_id.clone(), conversation.clone(), "hi", vec![]);
    let ver = store
        .save_run_state(
            &scope,
            "u-pg",
            &TenantScope::SingleTenant,
            &state,
            None,
        )
        .await
        .expect("save");
    assert_eq!(ver, 1);

    store
        .save_event(
            AssistantRunEvent {
                run_id: run_id.clone(),
                tenant: TenantScope::SingleTenant,
                scope_key: scope.clone(),
                actor_user_id: "u-pg".into(),
                conversation_id: conversation.clone(),
                seq: 1,
                kind: AssistantRunEventKind::RunStarted,
                at_unix: 1,
            },
            1,
        )
        .await
        .expect("event");

    let events = store
        .events_after("u-pg", &scope, &run_id, 0, 10)
        .await
        .expect("events");
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0].kind, AssistantRunEventKind::RunStarted));

    let loaded = store
        .load_run_state("u-pg", &scope, &run_id)
        .await
        .expect("load")
        .expect("present");
    assert_eq!(loaded.0, 1);

    store
        .finish_turn(&mut thread, &state)
        .await
        .expect("finish");
    assert!(thread.active_run_id.is_none());
}
