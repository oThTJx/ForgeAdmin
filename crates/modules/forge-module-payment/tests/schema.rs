use forge_module_payment::payment_migration_fragments;

#[test]
fn payment_schema_has_expected_fragment_order_and_constraints() {
    let fragments = payment_migration_fragments();
    let names: Vec<_> = fragments
        .iter()
        .map(|fragment| fragment.name.clone())
        .collect();
    assert_eq!(
        names,
        vec![
            "payment-bindings",
            "payment-methods",
            "payment-attempts",
            "payment-notifications",
            "payment-refunds",
            "payment-active-attempts",
            "payment-rate-limits",
        ]
    );

    let all_sql = fragments
        .iter()
        .map(|fragment| fragment.up_sql.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(all_sql.contains("UNIQUE (public_id)"));
    assert!(all_sql.contains("UNIQUE (binding_id, scene)"));
    assert!(all_sql.contains("UNIQUE (tenant_id, out_trade_no)"));
    assert!(all_sql.contains("UNIQUE (binding_id, provider_event_id)"));
    assert!(all_sql.contains("UNIQUE (tenant_id, out_refund_no)"));
    assert!(all_sql.contains("payment_attempts_active_payable_idx"));
    assert!(all_sql.contains("WHERE status IN ('created', 'submitting', 'pending', 'unknown')"));
    assert!(all_sql.contains("payment_rate_limits"));
    assert!(all_sql.contains("payment_rate_limits_window_idx"));
}
