//! W7-2: entitlement snapshots drive menu/feature projection and upgrades.

use std::collections::{BTreeMap, BTreeSet};

use forge_module_system::entitlement::{
    diff, project_by_feature, EntitlementSnapshot, EntitlementStatus,
};

fn snapshot(
    features: &[&str],
    quotas: &[(&str, u64)],
    status: EntitlementStatus,
) -> EntitlementSnapshot {
    EntitlementSnapshot {
        tenant_product_id: "acme:mall".into(),
        features: features.iter().map(|f| (*f).to_string()).collect(),
        quotas: quotas
            .iter()
            .map(|(metric, limit)| ((*metric).to_string(), *limit))
            .collect(),
        trial_ends_at_unix: None,
        status,
    }
}

#[test]
fn projection_keeps_only_entitled_features() {
    let active = snapshot(&["orders", "reports"], &[], EntitlementStatus::Active);
    let items = vec![
        ("orders", "menu-orders"),
        ("reports", "menu-reports"),
        ("inventory", "menu-inventory"),
    ];
    assert_eq!(
        project_by_feature(items, &active),
        vec!["menu-orders", "menu-reports"]
    );

    let suspended = snapshot(&["orders", "reports"], &[], EntitlementStatus::Suspended);
    assert!(project_by_feature(vec![("orders", "menu-orders")], &suspended).is_empty());
}

#[test]
fn downgrade_reports_lost_features_and_keeps_the_instance() {
    let before = snapshot(
        &["orders", "reports"],
        &[("seats", 20)],
        EntitlementStatus::Active,
    );
    let after = snapshot(
        &["orders", "inventory"],
        &[("seats", 10)],
        EntitlementStatus::Active,
    );
    let delta = diff(
        &before,
        &after,
        &BTreeMap::from([("seats".to_string(), 15)]),
    );

    assert_eq!(delta.gained, BTreeSet::from(["inventory".to_string()]));
    assert_eq!(delta.lost, BTreeSet::from(["reports".to_string()]));
    assert_eq!(delta.over_quota, vec!["seats".to_string()]);
    // Downgrading never rewrites the instance identity.
    assert_eq!(after.tenant_product_id, "acme:mall");
}

#[test]
fn quota_is_only_reported_when_usage_exceeds_the_new_limit() {
    let before = snapshot(&[], &[("seats", 50)], EntitlementStatus::Active);
    let after = snapshot(&[], &[("seats", 10)], EntitlementStatus::Active);
    let under = diff(
        &before,
        &after,
        &BTreeMap::from([("seats".to_string(), 10)]),
    );
    assert!(under.over_quota.is_empty());
    // A metric with no limit in the new snapshot is unconstrained, not over.
    let unlimited = snapshot(&[], &[], EntitlementStatus::Active);
    assert!(diff(
        &before,
        &unlimited,
        &BTreeMap::from([("seats".to_string(), 999)])
    )
    .over_quota
    .is_empty());
}

#[test]
fn trial_expiry_and_status_gate_features() {
    let mut trial = snapshot(&["orders"], &[], EntitlementStatus::Trial);
    trial.trial_ends_at_unix = Some(1_000);
    assert!(trial.is_active(999));
    assert!(!trial.is_active(1_000));
    assert!(trial.is_active(999) && trial.supports("orders"));

    let expired = snapshot(&["orders"], &[], EntitlementStatus::Expired);
    assert!(!expired.is_active(0));
    assert!(!expired.supports("orders"));
}

#[test]
fn store_roundtrips_and_diffs_against_usage() {
    use forge_module_system::entitlement::{EntitlementStore, MemoryEntitlementStore};

    let mut store = MemoryEntitlementStore::default();
    assert!(store.snapshot("acme:mall").is_none());

    let before = snapshot(
        &["orders", "reports"],
        &[("seats", 20)],
        EntitlementStatus::Active,
    );
    store.save(before.clone());
    assert_eq!(store.snapshot("acme:mall"), Some(before.clone()));

    let after = snapshot(&["orders"], &[("seats", 5)], EntitlementStatus::Active);
    let delta = store
        .diff(
            "acme:mall",
            &after,
            &BTreeMap::from([("seats".to_string(), 8)]),
        )
        .expect("known instance");
    assert_eq!(delta.lost, BTreeSet::from(["reports".to_string()]));
    assert_eq!(delta.over_quota, vec!["seats".to_string()]);
    assert!(store
        .diff("missing:mall", &after, &BTreeMap::new())
        .is_none());

    store.save(after.clone());
    assert_eq!(store.snapshot("acme:mall"), Some(after));
}

#[test]
fn product_features_must_be_a_subset_of_the_host() {
    use forge_module_system::entitlement::validate_product_features;

    let host = BTreeSet::from(["orders".to_string(), "reports".to_string()]);
    assert!(validate_product_features(&host, &BTreeSet::from(["orders".to_string()])).is_ok());

    let extra = BTreeSet::from(["orders".to_string(), "inventory".to_string()]);
    assert_eq!(
        validate_product_features(&host, &extra),
        Err(vec!["inventory".to_string()])
    );
}

#[test]
fn menu_projection_cuts_only_the_hosted_features_that_are_lost() {
    use forge_module_system::entitlement::project_menus;

    let hosted = BTreeSet::from(["forge.module.ai".to_string()]);
    let menus = vec![
        ("core.menu".to_string(), None),
        (
            "mall.menu".to_string(),
            Some("forge.module.mall".to_string()),
        ),
        ("ai.menu".to_string(), Some("forge.module.ai".to_string())),
        (
            "platform.menu".to_string(),
            Some("forge.host.core".to_string()),
        ),
    ];

    let entitled = snapshot(&[], &[], EntitlementStatus::Active);
    assert_eq!(
        project_menus(&menus, &hosted, &entitled),
        vec![
            "core.menu".to_string(),
            "mall.menu".to_string(),
            "platform.menu".to_string()
        ]
    );

    let with_ai = snapshot(&["forge.module.ai"], &[], EntitlementStatus::Active);
    assert_eq!(project_menus(&menus, &hosted, &with_ai).len(), 4);

    let suspended = snapshot(&["forge.module.ai"], &[], EntitlementStatus::Suspended);
    assert_eq!(
        project_menus(&menus, &hosted, &suspended),
        vec![
            "core.menu".to_string(),
            "mall.menu".to_string(),
            "platform.menu".to_string()
        ]
    );
}
