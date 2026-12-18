use forge_module_system::SharedCatalog;
use forge_seed::{report, SeedContext, SeedFuture, SeedReport, Seeder};

/// Inserts products that the embedded `products.toml` gained after a deployment
/// was first seeded. Existing rows are operator-owned and never overwritten;
/// every insert bumps the catalog version, so the LISTEN/NOTIFY refresh picks it
/// up without a restart.
pub struct ProductSeeder {
    pub catalog: SharedCatalog,
    pub products: Vec<forge_module_system::Product>,
}

impl Seeder for ProductSeeder {
    fn id(&self) -> &'static str {
        "forge.host.products"
    }

    fn version(&self) -> u64 {
        // v2: product apps/features/capability_menu_ids (no menu_mode/menu_scope).
        2
    }

    fn order(&self) -> i32 {
        15
    }

    fn checksum(&self) -> &str {
        "v2-product-features-capability-menu-ids"
    }

    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            let upserted = upsert_missing(&self.catalog, &self.products)
                .await
                .map_err(|message| forge_seed::SeedError::RunFailed {
                    id: self.id().into(),
                    message,
                })?;
            Ok(report(upserted as u64, 0))
        })
    }
}

/// Insert seed products that are not in the store yet. Existing rows are
/// operator-owned and never overwritten.
pub(crate) async fn upsert_missing(
    catalog: &SharedCatalog,
    products: &[forge_module_system::Product],
) -> Result<usize, String> {
    let existing: std::collections::BTreeSet<String> = catalog
        .list_products()
        .await?
        .into_iter()
        .map(|product| product.id)
        .collect();
    let mut upserted = 0;
    for product in products {
        if existing.contains(&product.id) {
            continue;
        }
        catalog.upsert_product(product.clone()).await?;
        upserted += 1;
    }
    Ok(upserted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_module_system::MemoryCatalog;
    use std::sync::Arc;

    #[tokio::test]
    async fn inserts_missing_products_and_keeps_operator_edits() {
        let catalog: SharedCatalog = Arc::new(MemoryCatalog::new());
        let mut seed = crate::products::load_products(None).expect("embedded products");
        seed.push(forge_module_system::Product {
            id: "content.suite".into(),
            title: "Content".into(),
            apps: vec!["forge.app.cms".into()],
            capability_menu_ids: vec!["content.cms".into()],
            ..Default::default()
        });
        let mut edited = seed
            .iter()
            .find(|product| product.id == "commerce.suite")
            .expect("commerce.suite")
            .clone();
        edited.title = "Operator commerce".into();
        edited.home_path = String::new();
        catalog.upsert_product(edited).await.unwrap();
        let before = catalog.product_catalog_version().await.unwrap();

        let upserted = upsert_missing(&catalog, &seed).await.unwrap();
        assert_eq!(upserted, seed.len() - 1, "existing product is skipped");
        let products = catalog.list_products().await.unwrap();
        let ids: std::collections::BTreeSet<_> =
            products.iter().map(|product| product.id.as_str()).collect();
        assert!(ids.contains("commerce.suite"));
        assert!(ids.contains("content.suite"));
        assert!(!ids.contains("platform.console"));
        assert!(!ids.contains("tenant.admin"));
        let commerce = products
            .iter()
            .find(|product| product.id == "commerce.suite")
            .unwrap();
        assert_eq!(commerce.title, "Operator commerce");
        assert_eq!(
            commerce.features,
            vec![
                "forge.module.distribution".to_string(),
                "forge.module.payment".to_string(),
                "forge.module.ai".to_string(),
                "forge.module.integrations".to_string(),
                "forge.module.messaging_business".to_string()
            ]
        );
        assert_eq!(
            commerce.capability_menu_ids,
            vec![
                "biz.mall".to_string(),
                "content.cms".to_string(),
                "biz.distribution".to_string(),
                "biz.payment".to_string(),
                "ops.messaging.business".to_string(),
                "ops.infra.mail".to_string(),
                "ops.infra.sms".to_string(),
                "ops.infra.storage".to_string(),
                "ops.infra.channels".to_string(),
                "ops.ai.connections".to_string()
            ]
        );
        assert!(
            commerce.home_path.is_empty(),
            "operator row is never backfilled or overwritten"
        );
        assert!(catalog.product_catalog_version().await.unwrap() > before);
    }
}
