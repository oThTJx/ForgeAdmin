use forge_module_payment::payment_migration_fragments;

#[test]
fn payment_schema_is_a_single_complete_baseline() {
    let fragments = payment_migration_fragments();
    assert_eq!(fragments.len(), 1);
    assert_eq!(fragments[0].name, "schema-baseline");
    let all_sql = &fragments[0].up_sql;
    assert!(all_sql.contains("UNIQUE (public_id)"));
    assert!(all_sql.contains("UNIQUE (binding_id, scene)"));
    assert!(all_sql.contains("UNIQUE (tenant_id, tenant_product_id, out_trade_no)"));
    assert!(all_sql.contains("UNIQUE (binding_id, provider_event_id)"));
    assert!(all_sql.contains("UNIQUE (tenant_id, tenant_product_id, out_refund_no)"));
    assert!(all_sql.contains("payment_attempts_active_payable_idx"));
    assert!(all_sql.contains("WHERE (status = ANY (ARRAY['created'::text, 'submitting'::text, 'pending'::text, 'unknown'::text]))"));
    assert!(all_sql.contains("payment_rate_limits"));
    assert!(all_sql.contains("payment_rate_limits_window_idx"));
    // Three-layer config scopes: deployment | tenant | tenant_product.
    for table in ["payment_bindings", "payment_methods"] {
        assert!(all_sql.contains(&format!("{table}_scope_idx")));
    }
    assert!(all_sql.contains("'tenant_product'::text"));
    assert!(all_sql.contains("tenant_product_id text"));
    assert!(all_sql.contains(
        "data_scope = 'deployment'::text AND tenant_id IS NULL AND tenant_product_id IS NULL"
    ));
    assert!(all_sql.contains(
        "data_scope = 'tenant_product'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NOT NULL AND tenant_product_id <> ''::text"
    ));
}
