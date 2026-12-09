#[test]
fn reconcile_and_redrive_operations_are_mounted() {
    let routes: Vec<String> = forge_module_payment::payment_admin_route_catalog()
        .routes()
        .keys()
        .cloned()
        .collect();
    assert!(routes.contains(&"POST /admin/payment-attempts/{id}/reconcile".into()));
    assert!(routes.contains(&"POST /admin/payment-notifications/{id}/redrive".into()));
    assert!(routes.contains(&"GET /admin/payment-refunds".into()));
}
