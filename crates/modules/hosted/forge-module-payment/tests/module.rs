use forge_admin_runtime::MenuSurface;
use forge_module_payment::{PaymentModule, MODULE_ID};
use std::collections::BTreeSet;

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

#[test]
fn payment_menus_split_control_and_capability_surfaces() {
    let seeds = forge_module_payment::contributed_menu_seeds();
    let by_id = |id: &str| {
        seeds
            .iter()
            .find(|seed| seed.id == id)
            .unwrap_or_else(|| panic!("missing menu seed {id}"))
    };

    for id in ["system.infra.payment", "system.infra.payment.operations"] {
        let seed = by_id(id);
        assert_eq!(seed.surface, Some(MenuSurface::Control), "{id}");
        assert_eq!(seed.owner_id, MODULE_ID, "{id}");
    }

    let capability = by_id("biz.payment");
    assert_eq!(capability.surface, Some(MenuSurface::Capability));
    assert_eq!(capability.owner_id, MODULE_ID);
    assert_eq!(capability.permission.as_deref(), Some("payment.access"));
    assert_eq!(
        capability.component_key.as_deref(),
        Some("system.infra.payment")
    );
    assert_eq!(capability.path.as_deref(), Some("/biz/payment"));
    assert_ne!(
        capability.path.as_deref(),
        by_id("system.infra.payment").path.as_deref()
    );

    let update_button = by_id("button:biz.payment.update");
    assert_eq!(update_button.parent_id.as_deref(), Some("biz.payment"));
    assert_eq!(update_button.surface, Some(MenuSurface::Capability));
    assert_eq!(update_button.permission.as_deref(), Some("payment.update"));
    assert!(!update_button.visible);

    for seed in &seeds {
        assert!(seed.surface.is_some(), "seed {} missing surface", seed.id);
        assert_eq!(seed.owner_id, MODULE_ID, "seed {}", seed.id);
        if let Some(permission) = seed.permission.as_deref() {
            assert!(
                forge_module_payment::contributed_permission_codes()
                    .iter()
                    .any(|code| code == permission),
                "seed {} carries unpublished permission {permission}",
                seed.id
            );
        }
    }
    let ids: BTreeSet<_> = seeds.iter().map(|seed| seed.id.as_str()).collect();
    assert_eq!(ids.len(), seeds.len(), "duplicate menu seed ids");
    let paths: BTreeSet<_> = seeds
        .iter()
        .filter_map(|seed| seed.path.as_deref())
        .collect();
    assert_eq!(paths.len(), 3, "duplicate menu paths");
}
