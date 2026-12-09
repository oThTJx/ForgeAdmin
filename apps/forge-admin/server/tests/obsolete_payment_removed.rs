use forge_module_integrations::catalog;

#[test]
fn flat_payment_provider_cards_and_obsolete_routes_are_absent() {
    assert!(catalog().iter().all(|provider| provider.kind != "payment"));
    assert!(
        !catalog()
            .iter()
            .any(|provider| provider.provider_key == "wechat_pay"
                || provider.provider_key == "alipay")
    );

    let paths: Vec<String> = forge_module_payment::payment_public_route_catalog()
        .routes()
        .keys()
        .map(|key| key.split_once(' ').unwrap().1.to_string())
        .collect();
    assert!(!paths.iter().any(|path| path == "/member/payments/intent"));
    assert!(!paths
        .iter()
        .any(|path| path == "/webhooks/payment/wechat_pay"));
    assert!(!paths.iter().any(|path| path == "/webhooks/payment/alipay"));
    assert!(paths
        .iter()
        .any(|path| path == "/webhooks/payment/{provider}/{binding_public_id}"));
}

#[test]
fn the_runtime_has_no_obsolete_payment_event_store_module() {
    let manifest = include_str!("../../../../crates/modules/forge-module-integrations/src/lib.rs");
    assert!(!manifest.contains("mod webhooks"));
    assert!(!manifest.contains("mod payment_events"));
    assert!(!manifest.contains("mod payment_verify"));
}
