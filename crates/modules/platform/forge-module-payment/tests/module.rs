use forge_module_payment::{PaymentModule, MODULE_ID};

#[test]
fn payment_descriptor_declares_required_seams() {
    let descriptor = PaymentModule::catalog_descriptor();
    assert_eq!(descriptor.id.0, MODULE_ID);
    assert!(descriptor.provides.iter().any(|seam| seam == "payments"));
    assert!(descriptor
        .provides
        .iter()
        .any(|seam| seam == "jobs.payments"));
    assert!(descriptor
        .requires
        .iter()
        .any(|seam| seam == "integrations.vault"));
    assert!(descriptor.requires.iter().any(|seam| seam == "payer.auth"));
}
