use std::sync::Arc;

use forge_model::{
    AdmissionContext, AdmissionController, AdmissionDecision, AdmissionPolicyRecord, BudgetLedger,
    CompositeAdmissionController, ControlPlaneCandidate, InMemoryAdmissionController,
    MemoryBudgetLedger, RateLimitPolicy, RateLimitScope, SnapshotStore,
};
use forge_module_ai_api::ProviderFeedback;

fn ctx(scope: RateLimitScope, now: u64, tokens: u64) -> AdmissionContext {
    AdmissionContext {
        scope,
        now_unix_ms: now,
        estimated_tokens: tokens,
        tenant_id: None,
        budget_micros: None,
        reserve_micros: None,
        policy_id: None,
    }
}

#[test]
fn concurrency_releases_on_drop() {
    let controller = InMemoryAdmissionController::new(RateLimitPolicy {
        max_concurrency: Some(1),
        ..RateLimitPolicy::default()
    });
    let scope = RateLimitScope::Deployment("d1".into());
    let first = match controller.acquire(&ctx(scope.clone(), 1_000, 0)) {
        AdmissionDecision::Allowed { lease, .. } => *lease,
        other => panic!("expected allow, got {other:?}"),
    };
    match controller.acquire(&ctx(scope.clone(), 1_001, 0)) {
        AdmissionDecision::Denied { code, .. } => assert_eq!(code, "AI_RATE_LIMITED"),
        other => panic!("expected deny, got {other:?}"),
    }
    drop(first);
    match controller.acquire(&ctx(scope, 1_002, 0)) {
        AdmissionDecision::Allowed { .. } => {}
        other => panic!("expected allow after release, got {other:?}"),
    }
}

#[test]
fn shared_budget_ledger_cannot_overspend() {
    let ledger = MemoryBudgetLedger::shared();
    let a = InMemoryAdmissionController::with_budget(
        RateLimitPolicy::default(),
        Arc::clone(&ledger) as Arc<dyn forge_model::BudgetLedger>,
    );
    let b = InMemoryAdmissionController::with_budget(
        RateLimitPolicy::default(),
        Arc::clone(&ledger) as Arc<dyn forge_model::BudgetLedger>,
    );

    let mut ctx_a = ctx(RateLimitScope::Connection("c1".into()), 1_000, 10);
    ctx_a.tenant_id = Some("t1".into());
    ctx_a.budget_micros = Some(1_000);
    ctx_a.reserve_micros = Some(700);

    let mut lease = match a.acquire(&ctx_a) {
        AdmissionDecision::Allowed { lease, .. } => *lease,
        other => panic!("expected allow, got {other:?}"),
    };

    let mut ctx_b = ctx_a.clone();
    ctx_b.scope = RateLimitScope::Connection("c2".into());
    ctx_b.reserve_micros = Some(400);
    match b.acquire(&ctx_b) {
        AdmissionDecision::Denied { code, .. } => assert_eq!(code, "AI_BUDGET_EXCEEDED"),
        other => panic!("expected budget deny, got {other:?}"),
    }

    lease.commit_budget(500);
    assert_eq!(ledger.spent_micros("t1"), 500);
}

#[test]
fn over_budget_rejects_before_invoke() {
    let ledger = MemoryBudgetLedger::shared();
    let controller = InMemoryAdmissionController::with_budget(
        RateLimitPolicy::default(),
        ledger as Arc<dyn forge_model::BudgetLedger>,
    );
    let mut c = ctx(RateLimitScope::Credential("k1".into()), 1, 0);
    c.tenant_id = Some("t1".into());
    c.budget_micros = Some(100);
    c.reserve_micros = Some(200);
    match controller.acquire(&c) {
        AdmissionDecision::Denied { code, .. } => assert_eq!(code, "AI_BUDGET_EXCEEDED"),
        other => panic!("expected deny, got {other:?}"),
    }
}

#[test]
fn retry_after_feedback_creates_cooldown() {
    let controller = InMemoryAdmissionController::new(RateLimitPolicy::default());
    let scope = RateLimitScope::Credential("k1".into());
    controller.apply_provider_feedback(
        &scope,
        &ProviderFeedback {
            retry_after_ms: Some(5_000),
            remaining_requests: Some(0),
            remaining_tokens: Some(0),
            request_reset_at_unix_ms: None,
            token_reset_at_unix_ms: None,
        },
    );
    match controller.acquire(&ctx(scope.clone(), now_approx(), 1)) {
        AdmissionDecision::Denied {
            code,
            retry_after_ms,
            ..
        } => {
            assert_eq!(code, "AI_RATE_LIMITED");
            assert!(retry_after_ms.unwrap_or(0) > 0);
        }
        other => panic!("expected cooldown deny, got {other:?}"),
    }
}

#[test]
fn provider_remaining_headers_update_window() {
    let controller = InMemoryAdmissionController::new(RateLimitPolicy::default());
    let scope = RateLimitScope::Connection("c1".into());
    controller.apply_provider_feedback(
        &scope,
        &ProviderFeedback {
            retry_after_ms: None,
            remaining_requests: Some(1),
            remaining_tokens: Some(5),
            ..ProviderFeedback::default()
        },
    );
    let _lease = match controller.acquire(&ctx(scope.clone(), 10, 3)) {
        AdmissionDecision::Allowed { lease, .. } => *lease,
        other => panic!("expected allow, got {other:?}"),
    };
    match controller.acquire(&ctx(scope, 11, 3)) {
        AdmissionDecision::Denied { message, .. } => {
            assert!(message.contains("remaining"));
        }
        other => panic!("expected remaining deny, got {other:?}"),
    }
}

#[test]
fn composite_preserves_order_and_denies_stably() {
    let rpm = Arc::new(InMemoryAdmissionController::new(RateLimitPolicy {
        requests_per_minute: Some(1),
        ..RateLimitPolicy::default()
    })) as Arc<dyn AdmissionController>;
    let conc = Arc::new(InMemoryAdmissionController::new(RateLimitPolicy {
        max_concurrency: Some(10),
        ..RateLimitPolicy::default()
    })) as Arc<dyn AdmissionController>;
    let composite = CompositeAdmissionController::new(vec![rpm, conc]);
    let scope = RateLimitScope::Deployment("d1".into());
    let _first = match composite.acquire(&ctx(scope.clone(), 1_000, 0)) {
        AdmissionDecision::Allowed { lease, .. } => *lease,
        other => panic!("expected allow, got {other:?}"),
    };
    match composite.acquire(&ctx(scope, 1_001, 0)) {
        AdmissionDecision::Denied { code, .. } => assert_eq!(code, "AI_RATE_LIMITED"),
        other => panic!("expected deny, got {other:?}"),
    }
}

#[test]
fn unknown_bound_policy_id_denies() {
    let snap = SnapshotStore::empty();
    let mut candidate = ControlPlaneCandidate::default();
    candidate.admission_policies.by_id.insert(
        "known".into(),
        AdmissionPolicyRecord {
            id: "known".into(),
            version: 1,
            policy: RateLimitPolicy {
                requests_per_minute: Some(10),
                ..RateLimitPolicy::default()
            },
        },
    );
    snap.build_and_publish(candidate).expect("publish");
    let controller = InMemoryAdmissionController::new(RateLimitPolicy::default())
        .with_control_plane(snap.shared());
    let mut c = ctx(RateLimitScope::Connection("c1".into()), 1, 0);
    c.policy_id = Some("missing".into());
    match controller.acquire(&c) {
        AdmissionDecision::Denied { code, message, .. } => {
            assert_eq!(code, "AI_INVALID_REQUEST");
            assert!(message.contains("unknown admission policy"));
        }
        other => panic!("expected unknown policy deny, got {other:?}"),
    }
}

fn now_approx() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
