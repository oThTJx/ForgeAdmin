//! TenantProduct instance lifecycle: stable ids, soft uninstall, reactivation.

use forge_module_system::{
    tenant_product_instance_id, MemoryCatalog, ProductStore, TenantProductStatus, TenantRecord,
    TenantStatus, TenantStore,
};

fn tenant(id: &str) -> TenantRecord {
    TenantRecord {
        id: id.into(),
        name: id.into(),
        status: TenantStatus::Active,
        description: None,
        created_at: 0,
        updated_at: 0,
    }
}

#[tokio::test]
async fn assignment_keeps_stable_instance_id_across_unassign_and_reassign() {
    let catalog = MemoryCatalog::default();
    catalog
        .update_tenant_with_products(tenant("acme"), vec!["mall".into(), "cms".into()])
        .await
        .expect("assign");
    let first = catalog
        .get_tenant_product_instance("acme".into(), "mall".into())
        .await
        .unwrap()
        .expect("instance");
    assert_eq!(first.id, tenant_product_instance_id("acme", "mall"));
    assert_eq!(first.id, "acme:mall");
    assert_eq!(first.status, TenantProductStatus::Active);
    assert_eq!(
        catalog.list_tenant_products("acme".into()).await.unwrap(),
        vec!["cms".to_string(), "mall".to_string()]
    );

    catalog
        .update_tenant_with_products(tenant("acme"), vec!["cms".into()])
        .await
        .expect("unassign mall");
    assert_eq!(
        catalog.list_tenant_products("acme".into()).await.unwrap(),
        vec!["cms".to_string()]
    );
    let soft = catalog
        .get_tenant_product_instance("acme".into(), "mall".into())
        .await
        .unwrap()
        .expect("retained uninstalled instance");
    assert_eq!(soft.id, first.id);
    assert_eq!(soft.status, TenantProductStatus::Uninstalled);
    assert_eq!(
        catalog
            .list_tenant_product_instances("acme".into())
            .await
            .unwrap()
            .len(),
        2
    );
    assert!(!catalog.product_in_use("mall".into()).await.unwrap());
    assert!(catalog.product_in_use("cms".into()).await.unwrap());

    catalog
        .update_tenant_with_products(tenant("acme"), vec!["cms".into(), "mall".into()])
        .await
        .expect("reassign mall");
    let reactivated = catalog
        .get_tenant_product_instance("acme".into(), "mall".into())
        .await
        .unwrap()
        .expect("reactivated");
    assert_eq!(reactivated.id, first.id);
    assert_eq!(reactivated.status, TenantProductStatus::Active);
    assert_eq!(reactivated.assigned_at_unix_ms, first.assigned_at_unix_ms);
    assert_eq!(
        catalog
            .get_tenant_product_instance_by_id(first.id.clone())
            .await
            .unwrap()
            .map(|row| row.id),
        Some(first.id)
    );
}

#[tokio::test]
async fn deleting_tenant_cascades_instances() {
    let catalog = MemoryCatalog::default();
    catalog
        .update_tenant_with_products(tenant("acme"), vec!["mall".into()])
        .await
        .unwrap();
    catalog.delete_tenant("acme".into()).await.unwrap();
    assert!(catalog
        .list_tenant_product_instances("acme".into())
        .await
        .unwrap()
        .is_empty());
    assert!(catalog.get_tenant("acme".into()).await.unwrap().is_none());
    assert!(!catalog.product_in_use("mall".into()).await.unwrap());
}
