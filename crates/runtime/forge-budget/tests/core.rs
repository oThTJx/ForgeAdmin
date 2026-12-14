use forge_budget::{
    compute_status, validate_policy, BudgetBook, BudgetBookError, BudgetLedger,
    BudgetPolicyCatalog, BudgetPolicyRecord, BudgetScope, BudgetState, BudgetWindow,
    MemoryBudgetLedger, ReserveOutcome, ReserveRequest, DEFAULT_RESERVATION_TTL_MS,
};

const DAY_2026_12_13: u64 = 1_797_120_000_000; // 2026-12-13T00:00:00Z
const NOON: u64 = DAY_2026_12_13 + 12 * 3_600_000;

fn policy(
    id: &str,
    tenant_id: Option<&str>,
    route: Option<&str>,
    limit_micros: u64,
) -> BudgetPolicyRecord {
    BudgetPolicyRecord {
        id: id.into(),
        version: 1,
        name: id.into(),
        scope: BudgetScope {
            tenant_id: tenant_id.map(str::to_string),
            route: route.map(str::to_string),
        },
        budget_window: BudgetWindow::Day,
        limit_micros,
        hard_stop: true,
        alert_thresholds_bps: vec![5_000, 8_000, 10_000],
        status: BudgetState::Active,
        description: None,
        created_at_unix_ms: 0,
        updated_at_unix_ms: 0,
    }
}

fn reserve(
    ledger: &MemoryBudgetLedger,
    policy: &BudgetPolicyRecord,
    request: &str,
    micros: u64,
    now: u64,
) -> ReserveOutcome {
    ledger
        .reserve(ReserveRequest {
            policy,
            request_id: request,
            estimated_micros: micros,
            now_unix_ms: now,
        })
        .unwrap()
}

#[test]
fn policy_validation_rejects_zero_limit_and_bad_thresholds() {
    let mut record = policy("p", None, None, 1_000);
    assert!(validate_policy(&record).is_ok());

    record.limit_micros = 0;
    assert!(validate_policy(&record)
        .unwrap_err()
        .to_string()
        .contains("positive"));

    let mut record = policy("p", None, None, 1_000);
    record.alert_thresholds_bps = vec![8_000, 5_000];
    assert!(validate_policy(&record)
        .unwrap_err()
        .to_string()
        .contains("ascending"));

    record.alert_thresholds_bps = vec![];
    assert!(validate_policy(&record)
        .unwrap_err()
        .to_string()
        .contains("at least one"));
}

#[test]
fn catalog_applies_every_scope_narrowest_first() {
    let mut catalog = BudgetPolicyCatalog::default();
    for row in [
        policy("platform", None, None, 10_000),
        policy("tenant", Some("t1"), None, 5_000),
        policy("route_global", None, Some("assistant.chat"), 3_000),
        policy("route_tenant", Some("t1"), Some("assistant.chat"), 2_000),
        policy("other_tenant", Some("t2"), None, 1_000),
        policy("other_route", Some("t1"), Some("crm.chat"), 1_000),
    ] {
        catalog.by_id.insert(row.id.clone(), row);
    }
    let ids: Vec<_> = catalog
        .applicable(Some("t1"), "assistant.chat")
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, ["route_tenant", "route_global", "tenant", "platform"]);
}

#[test]
fn hard_stop_reserves_and_denies_over_limit() {
    let ledger = MemoryBudgetLedger::new();
    let record = policy("p", None, None, 1_000);
    assert!(matches!(
        reserve(&ledger, &record, "r1", 700, NOON),
        ReserveOutcome::Reserved(_)
    ));
    assert!(matches!(
        reserve(&ledger, &record, "r2", 400, NOON),
        ReserveOutcome::Denied(_)
    ));
    let status = ledger.snapshot(&record, NOON).unwrap();
    assert_eq!(status.reserved_micros, 700);
    assert_eq!(status.used_bps, 7_000);
}

#[test]
fn settle_books_actual_not_estimate_and_is_idempotent() {
    let ledger = MemoryBudgetLedger::new();
    let record = policy("p", None, None, 10_000);
    let lease = match reserve(&ledger, &record, "r1", 700, NOON) {
        ReserveOutcome::Reserved(lease) => lease,
        other => panic!("expected reserved, got {other:?}"),
    };
    ledger.settle(&lease, 500, NOON).unwrap();
    ledger.settle(&lease, 500, NOON).unwrap();
    let status = ledger.snapshot(&record, NOON).unwrap();
    assert_eq!(status.spent_micros, 500);
    assert_eq!(status.reserved_micros, 0);
}

#[test]
fn released_hold_frees_pressure() {
    let ledger = MemoryBudgetLedger::new();
    let record = policy("p", None, None, 1_000);
    let lease = match reserve(&ledger, &record, "r1", 900, NOON) {
        ReserveOutcome::Reserved(lease) => lease,
        other => panic!("expected reserved, got {other:?}"),
    };
    ledger.release(&lease).unwrap();
    assert!(matches!(
        reserve(&ledger, &record, "r2", 900, NOON),
        ReserveOutcome::Reserved(_)
    ));
}

#[test]
fn expired_reservations_do_not_hold_budget() {
    let ledger = MemoryBudgetLedger::new();
    let record = policy("p", None, None, 1_000);
    assert!(matches!(
        reserve(&ledger, &record, "r1", 900, NOON),
        ReserveOutcome::Reserved(_)
    ));
    let later = NOON + DEFAULT_RESERVATION_TTL_MS + 1;
    assert!(matches!(
        reserve(&ledger, &record, "r2", 900, later),
        ReserveOutcome::Reserved(_)
    ));
    let status = ledger.snapshot(&record, later).unwrap();
    assert_eq!(status.reserved_micros, 900);
}

#[test]
fn window_resets_daily() {
    let ledger = MemoryBudgetLedger::new();
    let record = policy("p", None, None, 1_000);
    let lease = match reserve(&ledger, &record, "r1", 500, NOON) {
        ReserveOutcome::Reserved(lease) => lease,
        other => panic!("expected reserved, got {other:?}"),
    };
    ledger.settle(&lease, 500, NOON).unwrap();
    assert_eq!(ledger.snapshot(&record, NOON).unwrap().spent_micros, 500);
    let next_day = NOON + 86_400_000;
    assert_eq!(ledger.snapshot(&record, next_day).unwrap().spent_micros, 0);
}

#[test]
fn soft_stop_records_spend_and_alerts_once_per_threshold() {
    let ledger = MemoryBudgetLedger::new();
    let mut record = policy("p", None, None, 1_000);
    record.hard_stop = false;
    record.alert_thresholds_bps = vec![5_000, 8_000, 10_000];
    for (request, micros) in [("r1", 700), ("r2", 700)] {
        let lease = match reserve(&ledger, &record, request, micros, NOON) {
            ReserveOutcome::Reserved(lease) => lease,
            other => panic!("soft stop must not deny, got {other:?}"),
        };
        ledger.settle(&lease, micros, NOON).unwrap();
    }
    let status = ledger.snapshot(&record, NOON).unwrap();
    assert_eq!(status.spent_micros, 1_400);
    assert_eq!(status.used_bps, 14_000);
    let alerts = ledger.alerts(10).unwrap();
    assert_eq!(
        alerts.len(),
        3,
        "one alert per crossed threshold, deduplicated"
    );
    assert_eq!(
        alerts
            .iter()
            .map(|row| row.threshold_bps)
            .collect::<std::collections::BTreeSet<_>>(),
        [5_000, 8_000, 10_000].into_iter().collect()
    );
}

#[test]
fn book_rolls_back_earlier_holds_when_one_policy_denies() {
    let ledger = MemoryBudgetLedger::new();
    let permissive = policy("permissive", None, None, 10_000);
    let tight = policy("tight", None, None, 100);
    let book = BudgetBook::new(&ledger);
    let err = book
        .reserve(&[permissive.clone(), tight], "req", 500, NOON)
        .unwrap_err();
    assert!(matches!(err, BudgetBookError::Denied(_)));
    assert_eq!(
        ledger.snapshot(&permissive, NOON).unwrap().reserved_micros,
        0
    );
}

#[test]
fn status_projects_burn_and_window_end() {
    let record = policy("p", None, None, 1_000);
    let status = compute_status(&record, 600, 0, NOON);
    assert_eq!(status.used_bps, 6_000);
    assert_eq!(status.thresholds_crossed_bps, vec![5_000]);
    assert_eq!(status.burn_rate_micros_per_hour, Some(50));
    assert_eq!(status.projected_micros, Some(1_200));
    assert_eq!(
        status.window_end_unix_ms - status.window_start_unix_ms,
        86_400_000
    );
}
