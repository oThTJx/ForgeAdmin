//! Role product ownership + system flag round-trip (in-memory implementation).

use forge_module_system::{MemoryCatalog, RoleRecord, RoleScope, RoleStore};

#[tokio::test]
async fn system_role_round_trips_product_and_flag() {
    let catalog = MemoryCatalog::new();
    catalog
        .save_role(RoleRecord {
            id: "sys:p".into(),
            name: "P 管理员".into(),
            tenant_id: None,
            scope: RoleScope::Deployment,
            product_id: Some("p".into()),
            system: true,
            ..Default::default()
        })
        .await
        .unwrap();
    let row = catalog
        .get_platform_role("sys:p".into())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.product_id.as_deref(), Some("p"));
    assert!(row.system);
}
