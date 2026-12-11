#![cfg(feature = "postgres")]

//! Soft-skip without `FORGE_DATABASE_URL`.

use forge_assistant::{
    AssistantAgentStore, AssistantMessage, AssistantRunEvent, AssistantRunEventKind,
    AssistantThread, Audience, ModelAttemptStore, PgAssistantAgentStore,
    ASSISTANT_AGENT_SCHEMA_SQL, ASSISTANT_RETENTION_SCHEMA_SQL, ASSISTANT_THREAD_LIST_SCHEMA_SQL,
};
use forge_contracts::agent::AgentRole;
use serde_json::json;
use forge_contracts::agent::{AgentRunState, ModelAttempt, ModelAttemptStatus};
use forge_contracts::capability::TenantScope;
use forge_data::{Executor, Statement};
use forge_data_postgres::PgDatabase;
use forge_kernel::core::TenantId;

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
    for statement in ASSISTANT_RETENTION_SCHEMA_SQL
        .split(';')
        .map(str::trim)
        .filter(|sql| !sql.is_empty())
    {
        db.execute(Statement::new(statement, Vec::new()))
            .await
            .unwrap_or_else(|e| panic!("schema `{statement}`: {e}"));
    }
    for statement in ASSISTANT_THREAD_LIST_SCHEMA_SQL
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
            deleted_at_unix: None,
            updated_at_unix: 0,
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
        .save_run_state(&scope, "u-pg", &TenantScope::SingleTenant, &state, None)
        .await
        .expect("save");
    assert_eq!(ver, 1);

    store
        .append_event(AssistantRunEvent {
            run_id: run_id.clone(),
            tenant: TenantScope::SingleTenant,
            scope_key: scope.clone(),
            actor_user_id: "u-pg".into(),
            conversation_id: conversation.clone(),
            seq: 0,
            kind: AssistantRunEventKind::RunStarted,
            at_unix: 1,
        })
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

#[tokio::test(flavor = "multi_thread")]
async fn pg_model_attempt_round_trip() {
    let Some(db) = connect().await else {
        return;
    };
    ensure_schema(&db).await;
    let store = PgAssistantAgentStore::new(&db);
    let scope = TenantScope::SingleTenant.scope_key();
    let run_id = format!("pg-attempt-run-{}", uuid::Uuid::new_v4());
    let state = AgentRunState::new(
        run_id.clone(),
        format!("pg-attempt-conv-{}", uuid::Uuid::new_v4()),
        "hi",
        vec![],
    );
    store
        .save_run_state(
            &scope,
            "u-pg-attempt",
            &TenantScope::SingleTenant,
            &state,
            None,
        )
        .await
        .expect("save run");

    store
        .begin_attempt(ModelAttempt {
            run_id: run_id.clone(),
            turn: 1,
            attempt_id: "attempt-1".into(),
            status: ModelAttemptStatus::InFlight,
            started_at_unix: 1,
            finished_at_unix: None,
        })
        .await
        .expect("begin attempt");
    store
        .finish_attempt(&run_id, "attempt-1", ModelAttemptStatus::Completed, 2)
        .await
        .expect("finish attempt");
    let rows = db
        .fetch_all(Statement::new(
            "SELECT status FROM assistant_model_attempt WHERE run_id = $1 AND attempt_id = 'attempt-1'",
            vec![forge_data::Value::String(run_id)],
        ))
        .await
        .expect("attempt row");
    assert_eq!(
        rows[0].get("status"),
        Some(&forge_data::Value::String("completed".into()))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn pg_retention_preserves_tenant_and_tombstone() {
    let Some(db) = connect().await else {
        return;
    };
    ensure_schema(&db).await;
    let store = PgAssistantAgentStore::new(&db);
    let tenant = TenantScope::Tenant(TenantId::new("acme").unwrap());
    let scope = tenant.scope_key();
    let conversation = format!("pg-retention-conv-{}", uuid::Uuid::new_v4());
    let run_id = format!("pg-retention-run-{}", uuid::Uuid::new_v4());
    store
        .upsert_thread(AssistantThread {
            conversation_id: conversation.clone(),
            actor_user_id: "u-pg-retention".into(),
            tenant: tenant.clone(),
            scope_key: scope.clone(),
            audience: Audience::Operator,
            summary: String::new(),
            active_run_id: None,
            version: 1,
            deleted_at_unix: None,
            updated_at_unix: 0,
        })
        .await
        .expect("thread");
    let mut state = AgentRunState::new(run_id.clone(), conversation, "secret", vec![]);
    state.status = forge_agent::AgentRunStatus::Done;
    state.messages.push(forge_agent::AgentMessage {
        role: forge_agent::AgentRole::User,
        content: "secret content".into(),
        name: None,
        tool_call_id: None,
        tool_calls: vec![],
    });
    store
        .save_run_state(&scope, "u-pg-retention", &tenant, &state, None)
        .await
        .expect("run");
    store
        .retain_terminal("u-pg-retention", &scope, &run_id, true)
        .await
        .expect("retain");

    let rows = db
        .fetch_all(Statement::new(
            r#"
            SELECT r.tenant_id, r.envelope, t.audit_refs
              FROM forge_agent_runs r
              JOIN assistant_run_tombstone t USING (run_id)
             WHERE r.run_id = $1
            "#,
            vec![forge_data::Value::String(run_id)],
        ))
        .await
        .expect("retention rows");
    assert_eq!(
        rows[0].get("tenant_id"),
        Some(&forge_data::Value::String("acme".into()))
    );
    let envelope = format!("{:?}", rows[0].get("envelope"));
    assert!(!envelope.contains("secret content"));
    assert!(matches!(
        rows[0].get("audit_refs"),
        Some(forge_data::Value::Json(_))
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_list_rename_delete() {
    let Some(db) = connect().await else {
        return;
    };
    ensure_schema(&db).await;
    let store = PgAssistantAgentStore::new(&db);
    let scope = TenantScope::SingleTenant.scope_key();
    let actor = format!("u-list-{}", uuid::Uuid::new_v4());
    let audience = Audience::Operator;
    let suffix = uuid::Uuid::new_v4();
    let c_old = format!("c-old-{suffix}");
    let c_mid = format!("c-mid-{suffix}");
    let c_new = format!("c-new-{suffix}");

    for cid in [&c_old, &c_mid, &c_new] {
        store
            .upsert_thread(AssistantThread {
                conversation_id: (*cid).clone(),
                actor_user_id: actor.clone(),
                tenant: TenantScope::SingleTenant,
                scope_key: scope.clone(),
                audience,
                summary: String::new(),
                active_run_id: None,
                version: 1,
                deleted_at_unix: None,
                updated_at_unix: 0,
            })
            .await
            .expect("upsert");
    }
    for (cid, epoch) in [(&c_old, 100i64), (&c_mid, 200), (&c_new, 300)] {
        db.execute(Statement::new(
            r#"
            UPDATE assistant_thread
               SET updated_at = to_timestamp($5)
             WHERE scope_key = $1 AND actor_user_id = $2
               AND audience = $3 AND conversation_id = $4
            "#,
            vec![
                forge_data::Value::String(scope.clone()),
                forge_data::Value::String(actor.clone()),
                forge_data::Value::String(audience.as_str().into()),
                forge_data::Value::String((*cid).clone()),
                forge_data::Value::I64(epoch),
            ],
        ))
        .await
        .expect("stamp");
    }
    store
        .append_message(
            AssistantMessage {
                conversation_id: c_new.clone(),
                scope_key: scope.clone(),
                actor_user_id: actor.clone(),
                message_seq: 1,
                role: AgentRole::User,
                payload: json!({"content": "hi"}),
                run_id: None,
                at_unix: 1,
            },
            1,
        )
        .await
        .expect("msg1");
    store
        .append_message(
            AssistantMessage {
                conversation_id: c_new.clone(),
                scope_key: scope.clone(),
                actor_user_id: actor.clone(),
                message_seq: 2,
                role: AgentRole::Assistant,
                payload: json!({"content": "yo"}),
                run_id: None,
                at_unix: 2,
            },
            2,
        )
        .await
        .expect("msg2");

    let page1 = store
        .list_threads(&scope, &actor, audience, 2, None)
        .await
        .expect("list");
    assert_eq!(
        page1
            .iter()
            .map(|r| r.conversation_id.as_str())
            .collect::<Vec<_>>(),
        vec![c_new.as_str(), c_mid.as_str()]
    );
    assert_eq!(page1[0].message_count, 2);

    let page2 = store
        .list_threads(&scope, &actor, audience, 2, Some(page1[1].updated_at_unix))
        .await
        .expect("page2");
    assert_eq!(
        page2
            .iter()
            .map(|r| r.conversation_id.as_str())
            .collect::<Vec<_>>(),
        vec![c_old.as_str()]
    );

    store
        .rename_thread(&scope, &actor, audience, &c_mid, "renamed mid")
        .await
        .expect("rename");
    let renamed = store
        .load_thread(&actor, &scope, audience, &c_mid)
        .await
        .expect("load")
        .expect("thread");
    assert_eq!(renamed.summary, "renamed mid");

    store
        .delete_thread(&scope, &actor, audience, &c_new)
        .await
        .expect("delete");
    assert!(store
        .load_thread(&actor, &scope, audience, &c_new)
        .await
        .expect("load deleted")
        .is_none());
    assert!(store
        .load_messages(&actor, &scope, &c_new, 0, 10)
        .await
        .expect("msgs")
        .is_empty());
    let after = store
        .list_threads(&scope, &actor, audience, 10, None)
        .await
        .expect("after delete");
    assert!(!after.iter().any(|r| r.conversation_id == c_new));

    store
        .delete_thread(&scope, &actor, audience, &c_new)
        .await
        .expect("idempotent delete");
}
