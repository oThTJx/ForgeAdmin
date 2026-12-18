//! Mall memory store isolates rows per TenantProduct instance.

use forge_kernel::core::{with_tenant_product, TenantId, TenantProductScope};
use forge_module_mall::commerce::{CatalogStore, MerchantStore};
use forge_module_mall::{
    MemoryCommerceStore, Product, ProductFilter, Sku,
};

async fn in_scope<F: std::future::Future>(product: &str, fut: F) -> F::Output {
    let scope = TenantProductScope {
        tenant_id: TenantId::new("t1").expect("tenant"),
        tenant_product_id: product.into(),
    };
    with_tenant_product(scope, fut).await
}

fn product(title: &str) -> (Product, Vec<Sku>) {
    let product = Product {
        id: "shared-product".into(),
        merchant_id: "default".into(),
        category_id: Some("default".into()),
        brand_id: None,
        freight_template_id: None,
        title: title.into(),
        subtitle: None,
        description: None,
        images: Vec::new(),
        status: "on_sale".into(),
        sort: 0,
        sales: 0,
        tax_bps: 0,
        tenant_id: Some("t1".into()),
        deleted: false,
        version: 0,
        created_at_unix_ms: 1,
        updated_at_unix_ms: 1,
    };
    let sku = Sku {
        id: "shared-sku".into(),
        product_id: "shared-product".into(),
        merchant_id: "default".into(),
        code: "SKU-1".into(),
        spec: serde_json::json!({}),
        price_cents: 100,
        compare_at_cents: None,
        cost_cents: None,
        stock: 10,
        reserved: 0,
        status: "active".into(),
        version: 0,
        created_at_unix_ms: 1,
        updated_at_unix_ms: 1,
    };
    (product, vec![sku])
}

#[tokio::test]
async fn same_app_data_is_isolated_per_tenant_product_scope() {
    let store = MemoryCommerceStore::new();

    in_scope("t1:p1", async {
        store.ensure_defaults().await.unwrap();
        let (product, skus) = product("Product P1");
        store.upsert_product(product, skus, "test").await.unwrap();
    })
    .await;
    in_scope("t1:p2", async {
        store.ensure_defaults().await.unwrap();
        assert!(store
            .get_product("shared-product")
            .await
            .unwrap()
            .is_none());
        let (product, skus) = product("Product P2");
        store.upsert_product(product, skus, "test").await.unwrap();
    })
    .await;

    in_scope("t1:p1", async {
        let found = store
            .get_product("shared-product")
            .await
            .unwrap()
            .expect("P1 product");
        assert_eq!(found.product.title, "Product P1");
        assert_eq!(
            store
                .list_products(ProductFilter::default())
                .await
                .unwrap()
                .len(),
            1
        );
    })
    .await;
    in_scope("t1:p2", async {
        let found = store
            .get_product("shared-product")
            .await
            .unwrap()
            .expect("P2 product");
        assert_eq!(found.product.title, "Product P2");
    })
    .await;
    assert!(store
        .get_product("shared-product")
        .await
        .unwrap()
        .is_none());
}
