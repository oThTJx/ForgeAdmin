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
        // v1: product surface (icon/sort/home_path) + menu_mode/menu_scope.
        // v2: backfill empty home_path/icon on existing product rows.
        2
    }

    fn order(&self) -> i32 {
        15
    }

    fn checksum(&self) -> &str {
        "v2-product-surface-backfill"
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
    let existing: std::collections::BTreeMap<String, forge_module_system::Product> = catalog
        .list_products()
        .await?
        .into_iter()
        .map(|product| (product.id.clone(), product))
        .collect();
    let mut upserted = 0;
    for product in products {
        match existing.get(&product.id) {
            None => {
                catalog.upsert_product(product.clone()).await?;
                upserted += 1;
            }
            // Surface backfill only: an empty home_path was never operator-set
            // (migration default); apps/menu scope stay operator-owned.
            Some(current)
                if current.home_path.trim().is_empty() && !product.home_path.trim().is_empty() =>
            {
                let mut patched = current.clone();
                patched.home_path = product.home_path.clone();
                if patched.icon.is_none() {
                    patched.icon = product.icon.clone();
                }
                catalog.upsert_product(patched).await?;
                upserted += 1;
            }
            Some(_) => {}
        }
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
        let seed = crate::products::load_products(None).expect("embedded products");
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
        assert_eq!(upserted, seed.len(), "two inserts plus one surface backfill");
        let products = catalog.list_products().await.unwrap();
        let ids: std::collections::BTreeSet<_> =
            products.iter().map(|product| product.id.as_str()).collect();
        assert!(ids.contains("platform.console"));
        assert!(ids.contains("tenant.admin"));
        let commerce = products
            .iter()
            .find(|product| product.id == "commerce.suite")
            .unwrap();
        assert_eq!(commerce.title, "Operator commerce");
        assert!(!commerce.home_path.is_empty(), "empty surface is backfilled");
        assert!(catalog.product_catalog_version().await.unwrap() > before);
    }
}
