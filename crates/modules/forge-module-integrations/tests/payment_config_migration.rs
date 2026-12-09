use forge_module_integrations::payment_migration_fragments;

#[test]
fn payment_migrations_create_new_authority_and_remove_old_one() {
    let fragments = payment_migration_fragments();
    assert!(fragments
        .iter()
        .any(|fragment| fragment.name == "integration-applications"));
    assert!(fragments
        .iter()
        .any(|fragment| fragment.name == "integration-merchant-credentials"));
    assert!(fragments
        .iter()
        .any(|fragment| fragment.name == "integration-provider-trust-keys"));
    assert!(fragments
        .iter()
        .any(|fragment| fragment.name == "remove-obsolete-payment-authority"));
    assert!(!fragments
        .iter()
        .any(|fragment| fragment.name.contains("backfill")));

    let cleanup = fragments
        .iter()
        .find(|fragment| fragment.name == "remove-obsolete-payment-authority")
        .expect("cleanup fragment");
    assert!(cleanup
        .up_sql
        .contains("DROP TABLE IF EXISTS forge_payment_webhook_events"));
    assert!(cleanup.up_sql.contains("'wechat_pay'"));
    assert!(cleanup.up_sql.contains("'wechat_mnp'"));
}
