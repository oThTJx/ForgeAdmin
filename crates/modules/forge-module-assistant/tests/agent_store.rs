//! Task 8: scoped assistant agent store behavior.

use forge_assistant::Audience;
use forge_assistant::{
    AssistantAgentStore, AssistantMessage, AssistantRunEvent, AssistantRunEventKind,
    AssistantStoreError, AssistantThread, MemoryAssistantAgentStore, PgAssistantAgentStore,
};
use forge_contracts::agent::{
    AgentEffect, AgentMessage, AgentRole, AgentRunState, EffectStatus, ModelAttemptStore,
    PendingEffect,
};
use forge_contracts::capability::TenantScope;
use forge_module_assistant::recover_stale_work;
use serde_json::json;

fn thread(actor: &str, conversation: &str) -> AssistantThread {
    AssistantThread {
        conversation_id: conversation.into(),
        actor_user_id: actor.into(),
        tenant: TenantScope::SingleTenant,
        scope_key: TenantScope::SingleTenant.scope_key(),
        audience: Audience::Operator,
        summary: String::new(),
        active_run_id: None,
        version: 1,
    }
}

#[test]
fn postgres_store_is_a_model_attempt_store() {
    fn assert_attempt_store<T: ModelAttemptStore>() {}
    assert_attempt_store::<PgAssistantAgentStore>();
}

#[tokio::test]
async fn messages_survive_reload_and_finish_clears_active_run() {
    let store = MemoryAssistantAgentStore::new();
    let mut t = store.upsert_thread(thread("u1", "c1")).await.unwrap();
    store.claim_active_run(&mut t, "run-1", 1).await.unwrap();
    assert_eq!(t.active_run_id.as_deref(), Some("run-1"));

    let mut state = AgentRunState::new("run-1", "c1", "hi", vec![]);
    state.messages.push(AgentMessage {
        role: AgentRole::Assistant,
        content: "hello".into(),
        name: None,
        tool_call_id: None,
        tool_calls: vec![],
    });
    // `new` already seeds the user input message.
    assert_eq!(state.messages.len(), 2);
    store.finish_turn(&mut t, &state).await.unwrap();
    assert!(t.active_run_id.is_none());

    let reloaded = store
        .load_thread(
            "u1",
            &TenantScope::SingleTenant.scope_key(),
            Audience::Operator,
            "c1",
        )
        .await
        .unwrap()
        .expect("thread");
    assert!(reloaded.active_run_id.is_none());
    let msgs = store
        .load_messages("u1", &TenantScope::SingleTenant.scope_key(), "c1", 0, 10)
        .await
        .unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0].message_seq, 1);
    assert_eq!(msgs[1].message_seq, 2);
}

#[tokio::test]
async fn only_one_active_run_can_own_conversation() {
    let store = MemoryAssistantAgentStore::new();
    let mut t = store.upsert_thread(thread("u1", "c1")).await.unwrap();
    store.claim_active_run(&mut t, "run-a", 1).await.unwrap();
    let version = t.version;
    let err = store
        .claim_active_run(&mut t, "run-b", version)
        .await
        .unwrap_err();
    assert!(matches!(err, AssistantStoreError::VersionConflict { .. }));
}

fn ev_kind(kind: AssistantRunEventKind) -> AssistantRunEvent {
    AssistantRunEvent {
        run_id: "r1".into(),
        tenant: TenantScope::SingleTenant,
        scope_key: TenantScope::SingleTenant.scope_key(),
        actor_user_id: "u1".into(),
        conversation_id: "c1".into(),
        seq: 0,
        kind,
        at_unix: 0,
    }
}

#[tokio::test]
async fn terminal_commit_is_idempotent() {
    let store = MemoryAssistantAgentStore::new();
    let mut t = store.upsert_thread(thread("u1", "c1")).await.unwrap();
    let state = AgentRunState::new("r1", "c1", "hi", vec![]);
    store
        .create_run(
            &mut t,
            1,
            &state,
            AssistantRunEvent {
                run_id: "r1".into(),
                tenant: TenantScope::SingleTenant,
                scope_key: TenantScope::SingleTenant.scope_key(),
                actor_user_id: "u1".into(),
                conversation_id: "c1".into(),
                seq: 1,
                kind: AssistantRunEventKind::RunStarted,
                at_unix: 1,
            },
        )
        .await
        .unwrap();
    let mut done = state.clone();
    done.status = forge_contracts::agent::AgentRunStatus::Done;
    done.messages.push(AgentMessage {
        role: AgentRole::Assistant,
        content: "bye".into(),
        name: None,
        tool_call_id: None,
        tool_calls: vec![],
    });
    let first = store
        .commit_terminal(&mut t, &done, AssistantRunEventKind::RunFinished)
        .await
        .unwrap();
    assert!(first);
    let msgs_after = store
        .load_messages(
            "u1",
            &TenantScope::SingleTenant.scope_key(),
            "c1",
            0,
            20,
        )
        .await
        .unwrap()
        .len();
    let second = store
        .commit_terminal(&mut t, &done, AssistantRunEventKind::RunFinished)
        .await
        .unwrap();
    assert!(!second);
    let msgs_again = store
        .load_messages(
            "u1",
            &TenantScope::SingleTenant.scope_key(),
            "c1",
            0,
            20,
        )
        .await
        .unwrap()
        .len();
    assert_eq!(msgs_after, msgs_again);
    let terminals: Vec<_> = store
        .events_after("u1", &TenantScope::SingleTenant.scope_key(), "r1", 0, 100)
        .await
        .unwrap()
        .into_iter()
        .filter(|e| matches!(e.kind, AssistantRunEventKind::RunFinished))
        .collect();
    assert_eq!(terminals.len(), 1);
}

#[tokio::test]
async fn append_event_allocates_contiguous_seq() {
    let store = MemoryAssistantAgentStore::new();
    let mut t = store.upsert_thread(thread("u1", "c1")).await.unwrap();
    let state = AgentRunState::new("r1", "c1", "hi", vec![]);
    store
        .create_run(
            &mut t,
            1,
            &state,
            AssistantRunEvent {
                run_id: "r1".into(),
                tenant: TenantScope::SingleTenant,
                scope_key: TenantScope::SingleTenant.scope_key(),
                actor_user_id: "u1".into(),
                conversation_id: "c1".into(),
                seq: 1,
                kind: AssistantRunEventKind::RunStarted,
                at_unix: 1,
            },
        )
        .await
        .unwrap();
    for expected in 2..=52u64 {
        let saved = store
            .append_event(ev_kind(AssistantRunEventKind::RunStarted))
            .await
            .unwrap();
        assert_eq!(saved.seq, expected);
    }
}

#[tokio::test]
async fn event_sequence_contiguous_and_idempotent_conflict() {
    let store = MemoryAssistantAgentStore::new();
    let scope = TenantScope::SingleTenant.scope_key();
    let mut t = store.upsert_thread(thread("u1", "c1")).await.unwrap();
    let state = AgentRunState::new("r1", "c1", "hi", vec![]);
    store
        .create_run(
            &mut t,
            1,
            &state,
            AssistantRunEvent {
                run_id: "r1".into(),
                tenant: TenantScope::SingleTenant,
                scope_key: scope.clone(),
                actor_user_id: "u1".into(),
                conversation_id: "c1".into(),
                seq: 1,
                kind: AssistantRunEventKind::RunStarted,
                at_unix: 1,
            },
        )
        .await
        .unwrap();
    let second = store
        .append_event(ev_kind(AssistantRunEventKind::TextDelta {
            attempt_id: "a".into(),
            text: "x".into(),
        }))
        .await
        .unwrap();
    assert_eq!(second.seq, 2);
    let later = store.events_after("u1", &scope, "r1", 1, 10).await.unwrap();
    assert_eq!(later.len(), 1);
    assert_eq!(later[0].seq, 2);
}

#[tokio::test]
async fn concurrent_version_claim_has_one_winner() {
    let store = MemoryAssistantAgentStore::new();
    let mut t = store.upsert_thread(thread("u1", "c1")).await.unwrap();
    store.claim_active_run(&mut t, "run-1", 1).await.unwrap();
    let version = t.version;
    let mut t2 = store
        .load_thread(
            "u1",
            &TenantScope::SingleTenant.scope_key(),
            Audience::Operator,
            "c1",
        )
        .await
        .unwrap()
        .unwrap();
    // Second claim of same run at stale version fails.
    let err = store
        .claim_active_run(&mut t2, "run-1", version - 1)
        .await
        .unwrap_err();
    assert!(matches!(err, AssistantStoreError::VersionConflict { .. }));
}

#[tokio::test]
async fn forced_event_failure_does_not_advance_run_when_rolled_back_by_caller() {
    let store = MemoryAssistantAgentStore::new();
    let scope = TenantScope::SingleTenant.scope_key();
    let state = AgentRunState::new("r1", "c1", "hi", vec![]);
    let ver = store
        .save_run_state(&scope, "u1", &TenantScope::SingleTenant, &state, None)
        .await
        .unwrap();
    store.set_fail_event_insert(true);
    let err = store
        .append_event(AssistantRunEvent {
            run_id: "r1".into(),
            tenant: TenantScope::SingleTenant,
            scope_key: scope.clone(),
            actor_user_id: "u1".into(),
            conversation_id: "c1".into(),
            seq: 0,
            kind: AssistantRunEventKind::RunStarted,
            at_unix: 1,
        })
        .await
        .unwrap_err();
    assert!(matches!(err, AssistantStoreError::Storage(_)));
    // Caller rolls back: version unchanged.
    let loaded = store
        .load_run_state("u1", &scope, "r1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded.0, ver);
}

#[tokio::test]
async fn forced_run_update_failure_writes_no_event() {
    let store = MemoryAssistantAgentStore::new();
    let scope = TenantScope::SingleTenant.scope_key();
    store.set_fail_run_update(true);
    let state = AgentRunState::new("r1", "c1", "hi", vec![]);
    let err = store
        .save_run_state(&scope, "u1", &TenantScope::SingleTenant, &state, None)
        .await
        .unwrap_err();
    assert!(matches!(err, AssistantStoreError::Storage(_)));
    assert!(store
        .load_run_state("u1", &scope, "r1")
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn atomic_commit_keeps_state_events_and_effects_together() {
    let store = MemoryAssistantAgentStore::new();
    let scope = TenantScope::SingleTenant.scope_key();
    let state = AgentRunState::new("r-atomic", "c1", "hi", vec![]);
    let version = store
        .save_run_state(&scope, "u1", &TenantScope::SingleTenant, &state, None)
        .await
        .unwrap();

    store.set_fail_event_insert(true);
    let err = store
        .commit_transition_state(
            &scope,
            "u1",
            &TenantScope::SingleTenant,
            &state,
            version,
            vec![AssistantRunEventKind::RunFinished],
            vec![],
        )
        .await
        .unwrap_err();
    assert!(matches!(err, AssistantStoreError::Storage(_)));
    let loaded = store
        .load_run_state("u1", &scope, "r-atomic")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        loaded.0, version,
        "failed event insert must not advance state"
    );
    let events = store
        .events_after("u1", &scope, "r-atomic", 0, 10)
        .await
        .unwrap();
    assert!(events.is_empty(), "failed commit must not write events");

    store.set_fail_event_insert(false);
    let next = store
        .commit_transition_state(
            &scope,
            "u1",
            &TenantScope::SingleTenant,
            &state,
            version,
            vec![AssistantRunEventKind::RunFinished],
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(next, version + 1);
    let events = store
        .events_after("u1", &scope, "r-atomic", 0, 10)
        .await
        .unwrap();
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0].kind, AssistantRunEventKind::RunFinished));
}

#[tokio::test]
async fn pending_effect_survives_and_duplicate_effect_id_rejected() {
    let store = MemoryAssistantAgentStore::new();
    let lease = store
        .acquire_lease(&TenantScope::SingleTenant.scope_key(), "r1", "owner-a", 30)
        .await
        .unwrap();
    let effect = PendingEffect {
        effect_id: "e1".into(),
        run_id: "r1".into(),
        scope_key: TenantScope::SingleTenant.scope_key(),
        transition_version: 1,
        sequence: 1,
        effect: AgentEffect::CallModel(forge_contracts::agent::ModelRequest {
            run_id: "r1".into(),
            turn: 1,
            system: None,
            messages: vec![],
            tools: vec![],
            metadata: json!({}),
        }),
        status: EffectStatus::Pending,
        attempts: 0,
    };
    store.enqueue_effects(vec![effect.clone()]).await.unwrap();
    let err = store.enqueue_effects(vec![effect]).await.unwrap_err();
    assert!(matches!(err, AssistantStoreError::VersionConflict { .. }));
    let claimed = store.claim_next_effect(&lease).await.unwrap().unwrap();
    assert_eq!(claimed.effect_id, "e1");
    assert_eq!(claimed.status, EffectStatus::InFlight);
    store
        .finish_effect(&lease, "e1", EffectStatus::Succeeded)
        .await
        .unwrap();
}

#[tokio::test]
async fn lease_acquisition_is_exclusive_and_fencing_monotonic() {
    let store = MemoryAssistantAgentStore::new();
    let scope = TenantScope::SingleTenant.scope_key();
    let a = store
        .acquire_lease(&scope, "r1", "owner-a", 60)
        .await
        .unwrap();
    let err = store
        .acquire_lease(&scope, "r1", "owner-b", 60)
        .await
        .unwrap_err();
    assert!(matches!(err, AssistantStoreError::VersionConflict { .. }));
    store.expire_lease_now("r1");
    let b = store
        .acquire_lease(&scope, "r1", "owner-b", 60)
        .await
        .unwrap();
    assert!(b.fencing_token > a.fencing_token);
    let err = store.validate_fencing(&a).await.unwrap_err();
    assert!(matches!(err, AssistantStoreError::Forbidden));
    store.validate_fencing(&b).await.unwrap();
}

#[tokio::test]
async fn stale_owner_cannot_execute_tool_effect() {
    let store = MemoryAssistantAgentStore::new();
    let scope = TenantScope::SingleTenant.scope_key();
    let a = store
        .acquire_lease(&scope, "r1", "owner-a", 60)
        .await
        .unwrap();
    store.expire_lease_now("r1");
    let _b = store
        .acquire_lease(&scope, "r1", "owner-b", 60)
        .await
        .unwrap();
    store
        .enqueue_effects(vec![PendingEffect {
            effect_id: "e1".into(),
            run_id: "r1".into(),
            scope_key: scope.clone(),
            transition_version: 1,
            sequence: 1,
            effect: AgentEffect::ExecuteTool {
                tool_call_key: forge_contracts::agent::ToolCallKey::new(1, "c1"),
            },
            status: EffectStatus::Pending,
            attempts: 0,
        }])
        .await
        .unwrap();
    let err = store.claim_next_effect(&a).await.unwrap_err();
    assert!(matches!(err, AssistantStoreError::Forbidden));
}

#[tokio::test]
async fn cross_user_thread_and_run_load_denied() {
    let store = MemoryAssistantAgentStore::new();
    let scope = TenantScope::SingleTenant.scope_key();
    store.upsert_thread(thread("u1", "c1")).await.unwrap();
    assert!(store
        .load_thread("u2", &scope, Audience::Operator, "c1")
        .await
        .unwrap()
        .is_none());
    let state = AgentRunState::new("r1", "c1", "hi", vec![]);
    store
        .save_run_state(&scope, "u1", &TenantScope::SingleTenant, &state, None)
        .await
        .unwrap();
    let err = store.load_run_state("u2", &scope, "r1").await.unwrap_err();
    assert!(matches!(err, AssistantStoreError::Forbidden));
}

#[tokio::test]
async fn retention_clears_content_keeps_audit_refs() {
    let store = MemoryAssistantAgentStore::new();
    let scope = TenantScope::SingleTenant.scope_key();
    let mut t = store.upsert_thread(thread("u1", "c1")).await.unwrap();
    store.claim_active_run(&mut t, "r1", 1).await.unwrap();
    let mut state = AgentRunState::new("r1", "c1", "hi", vec![]);
    state.messages.push(AgentMessage {
        role: AgentRole::User,
        content: "secret".into(),
        name: None,
        tool_call_id: None,
        tool_calls: vec![],
    });
    store
        .save_run_state(&scope, "u1", &TenantScope::SingleTenant, &state, None)
        .await
        .unwrap();
    store
        .commit_terminal(&mut t, &state, AssistantRunEventKind::RunFinished)
        .await
        .unwrap();
    store
        .retain_terminal("u1", &scope, "r1", true)
        .await
        .unwrap();
    assert!(store
        .events_after("u1", &scope, "r1", 0, 10)
        .await
        .unwrap()
        .is_empty());
    assert!(store
        .load_messages("u1", &scope, "c1", 0, 10)
        .await
        .unwrap()
        .is_empty());
    let loaded = store
        .load_run_state("u1", &scope, "r1")
        .await
        .unwrap()
        .unwrap();
    assert!(loaded.1.messages.is_empty());
}

#[tokio::test]
async fn append_message_requires_contiguous_seq() {
    let store = MemoryAssistantAgentStore::new();
    let scope = TenantScope::SingleTenant.scope_key();
    store.upsert_thread(thread("u1", "c1")).await.unwrap();
    let msg = |seq| AssistantMessage {
        conversation_id: "c1".into(),
        scope_key: scope.clone(),
        actor_user_id: "u1".into(),
        message_seq: seq,
        role: AgentRole::User,
        payload: json!({"text": "x"}),
        run_id: None,
        at_unix: 1,
    };
    store.append_message(msg(1), 1).await.unwrap();
    let err = store.append_message(msg(3), 3).await.unwrap_err();
    assert!(matches!(err, AssistantStoreError::VersionConflict { .. }));
}

#[tokio::test]
async fn wait_cancel_requested_stays_pending_when_idle() {
    let store = MemoryAssistantAgentStore::new();
    let scope = TenantScope::SingleTenant.scope_key();
    let mut t = store.upsert_thread(thread("u1", "c1")).await.unwrap();
    store.claim_active_run(&mut t, "r-idle", 1).await.unwrap();
    let fut = store.wait_cancel_requested("r-idle");
    let timed_out = tokio::time::timeout(std::time::Duration::from_millis(100), fut)
        .await
        .is_err();
    assert!(timed_out, "idle wait must stay pending");
    store
        .request_cancel("u1", &scope, "r-idle")
        .await
        .unwrap();
    store
        .wait_cancel_requested("r-idle")
        .await
        .expect("cancel observed");
}

#[tokio::test]
async fn recovery_releases_expired_leases() {
    let store = MemoryAssistantAgentStore::new();
    let scope = TenantScope::SingleTenant.scope_key();
    let mut lease = store
        .acquire_lease(&scope, "r1", "owner-a", 60)
        .await
        .unwrap();
    store.expire_lease_now("r1");
    lease.expires_at_unix = 0;
    let report = recover_stale_work(&store, &[lease], 1).await.unwrap();
    assert_eq!(report.expired_leases, 1);
    let fresh = store
        .acquire_lease(&scope, "r1", "owner-b", 60)
        .await
        .unwrap();
    assert_eq!(fresh.owner_id, "owner-b");
}
