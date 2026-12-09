#[test]
fn flat_payment_provider_cards_are_absent() {
    let providers = forge_module_integrations::catalog();
    assert!(
        providers.iter().all(|provider| provider.kind != "payment"),
        "payment belongs to the payment Module, not flat integration cards"
    );
    assert!(forge_module_integrations::find_provider("wechat_pay").is_none());
    assert!(forge_module_integrations::find_provider("alipay").is_none());
}

#[test]
fn obsolete_payment_routes_are_absent_from_integrations() {
    let legacy_module = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/webhooks.rs");
    assert!(
        !legacy_module.exists(),
        "obsolete payment callbacks and membership prepay endpoint must not remain"
    );
}
