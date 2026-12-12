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

#[test]
fn c_end_payment_routes_are_member_authenticated_not_public() {
    let member: Vec<String> = forge_module_payment::payment_member_route_catalog()
        .routes()
        .keys()
        .cloned()
        .collect();
    assert!(member.contains(&"POST /member/payments".into()));
    assert!(member.contains(&"GET /member/payment-methods".into()));

    let public: Vec<String> = forge_module_payment::payment_public_route_catalog()
        .routes()
        .keys()
        .cloned()
        .collect();
    assert!(!public.iter().any(|route| route.contains("/member/")));
}
