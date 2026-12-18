//! Distribution memory store isolates rows per TenantProduct instance.

use forge_kernel::core::{with_tenant_product, TenantId, TenantProductScope};
use forge_module_distribution::MemoryMemberDistribution;
use forge_module_distribution_api::{
    DistributionRule, DistributionRules, DistributorFilter, DistributorService, ReferralNetwork,
};

async fn in_scope<F: std::future::Future>(product: &str, fut: F) -> F::Output {
    let scope = TenantProductScope {
        tenant_id: TenantId::new("t1").expect("tenant"),
        tenant_product_id: product.into(),
    };
    with_tenant_product(scope, fut).await
}

#[tokio::test]
async fn same_tenant_products_do_not_share_distribution_state() {
    let store = MemoryMemberDistribution::new();

    in_scope("t1:p1", async {
        store
            .upsert_rule(DistributionRule {
                enabled: true,
                ..DistributionRule::default_for(Some("t1".into()))
            })
            .await
            .unwrap();
        let distributor = store.ensure_distributor("t1", "A").await.unwrap();
        assert_eq!(distributor.member_id, "A");
    })
    .await;

    in_scope("t1:p2", async {
        let rows = store
            .distributors(DistributorFilter {
                tenant_id: Some("t1".into()),
                ..DistributorFilter::default()
            })
            .await
            .unwrap();
        assert!(rows.is_empty(), "P2 must not see P1 distributor");
        let err = store.overview("t1", "A").await.unwrap_err();
        assert!(matches!(
            err,
            forge_module_distribution_api::ApiError::NotFound
        ));

        store
            .upsert_rule(DistributionRule {
                enabled: true,
                ..DistributionRule::default_for(Some("t1".into()))
            })
            .await
            .unwrap();
        store.ensure_distributor("t1", "B").await.unwrap();
        let rows = store
            .distributors(DistributorFilter {
                tenant_id: Some("t1".into()),
                ..DistributorFilter::default()
            })
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].distributor.member_id, "B");
    })
    .await;

    let unscoped = store
        .distributors(DistributorFilter {
            tenant_id: Some("t1".into()),
            ..DistributorFilter::default()
        })
        .await
        .unwrap();
    assert!(unscoped.is_empty());
}
