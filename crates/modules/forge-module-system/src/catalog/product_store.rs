//! Runtime product catalog persistence (ADR-030 §4.5).

use super::CatalogFuture;
use crate::product_catalog::Product;

/// Durable product definitions. `products.toml` seeds an empty store at boot;
/// afterwards the database is the authority.
pub trait ProductStore: Send + Sync {
    fn list_products(&self) -> CatalogFuture<'_, Vec<Product>>;

    fn get_product(&self, id: String) -> CatalogFuture<'_, Option<Product>>;

    fn upsert_product(&self, product: Product) -> CatalogFuture<'_, ()>;

    fn delete_product(&self, id: String) -> CatalogFuture<'_, ()>;

    /// True when any tenant is assigned this product (delete must fail closed).
    fn product_in_use(&self, id: String) -> CatalogFuture<'_, bool>;

    /// Monotonic catalog version, bumped inside every product write transaction.
    fn product_catalog_version(&self) -> CatalogFuture<'_, u64>;
}
