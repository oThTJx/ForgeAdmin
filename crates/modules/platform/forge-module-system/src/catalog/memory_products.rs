use super::*;
use crate::product_catalog::Product;

impl ProductStore for MemoryCatalog {
    fn list_products(&self) -> CatalogFuture<'_, Vec<Product>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            Ok(g.products.values().cloned().collect())
        })
    }
    fn get_product(&self, id: String) -> CatalogFuture<'_, Option<Product>> {
        Box::pin(async move {
            Ok(self
                .inner
                .lock()
                .expect("poison")
                .products
                .get(&id)
                .cloned())
        })
    }
    fn upsert_product(&self, product: Product) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            g.products.insert(product.id.clone(), product);
            g.product_version = g.product_version.saturating_add(1);
            Ok(())
        })
    }
    fn delete_product(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            g.products.remove(&id);
            g.product_version = g.product_version.saturating_add(1);
            Ok(())
        })
    }
    fn product_catalog_version(&self) -> CatalogFuture<'_, u64> {
        Box::pin(async move { Ok(self.inner.lock().expect("poison").product_version) })
    }
    fn product_in_use(&self, id: String) -> CatalogFuture<'_, bool> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            Ok(g.tenant_product_instances
                .iter()
                .any(|row| row.product_id == id && row.status != TenantProductStatus::Uninstalled))
        })
    }
}
