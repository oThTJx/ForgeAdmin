use super::*;
use crate::catalog::ProductStore;
use crate::product_catalog::{Product, ProductInclude, ProductMenuMode, ProductMenuScope};
use std::collections::BTreeMap;

impl ProductStore for PgCatalog {
    fn list_products(&self) -> CatalogFuture<'_, Vec<Product>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "SELECT id, title, title_i18n, icon, sort, home_path, menu_mode
                 FROM forge_products ORDER BY id",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(catalog_db)?;
            let app_rows = sqlx::query(
                "SELECT product_id, app_key FROM forge_product_apps
                 ORDER BY product_id, app_key",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(catalog_db)?;
            let include_rows = sqlx::query(
                "SELECT product_id, app_key, disabled FROM forge_product_includes
                 ORDER BY product_id, app_key",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(catalog_db)?;
            let feature_rows = sqlx::query(
                "SELECT product_id, feature_id FROM forge_product_features
                 ORDER BY product_id, feature_id",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(catalog_db)?;

            let mut apps: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for row in app_rows {
                apps.entry(row.get("product_id"))
                    .or_default()
                    .push(row.get("app_key"));
            }
            let mut includes: BTreeMap<String, Vec<ProductInclude>> = BTreeMap::new();
            for row in include_rows {
                let disabled: serde_json::Value = row.get("disabled");
                includes
                    .entry(row.get("product_id"))
                    .or_default()
                    .push(ProductInclude {
                        app_key: row.get("app_key"),
                        disabled: serde_json::from_value(disabled).unwrap_or_default(),
                    });
            }

            let mut features: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for row in feature_rows {
                features
                    .entry(row.get("product_id"))
                    .or_default()
                    .push(row.get("feature_id"));
            }

            let scope_rows = sqlx::query(
                "SELECT product_id, app_key, menu_id FROM forge_product_menu_scope
                 ORDER BY product_id, app_key, menu_id",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(catalog_db)?;
            let mut scopes: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
            for row in scope_rows {
                scopes
                    .entry(row.get("product_id"))
                    .or_default()
                    .entry(row.get("app_key"))
                    .or_default()
                    .push(row.get("menu_id"));
            }

            let mut products = Vec::with_capacity(rows.len());
            for row in rows {
                let id: String = row.get("id");
                let title_i18n: serde_json::Value = row.get("title_i18n");
                let menu_mode: String = row.get("menu_mode");
                let menu_scope = match menu_mode.as_str() {
                    "explicit" => scopes
                        .remove(&id)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|(app_key, menu_ids)| ProductMenuScope { app_key, menu_ids })
                        .collect(),
                    _ => Vec::new(),
                };
                products.push(Product {
                    apps: apps.remove(&id).unwrap_or_default(),
                    includes: includes.remove(&id).unwrap_or_default(),
                    features: features.remove(&id).unwrap_or_default(),
                    menu_mode: match menu_mode.as_str() {
                        "explicit" => ProductMenuMode::Explicit,
                        _ => ProductMenuMode::All,
                    },
                    menu_scope,
                    icon: row.get("icon"),
                    sort: row.get("sort"),
                    home_path: row.get("home_path"),
                    id,
                    title: row.get("title"),
                    title_i18n: serde_json::from_value(title_i18n).unwrap_or_default(),
                });
            }
            Ok(products)
        })
    }

    fn get_product(&self, id: String) -> CatalogFuture<'_, Option<Product>> {
        Box::pin(async move {
            Ok(self
                .list_products()
                .await?
                .into_iter()
                .find(|product| product.id == id))
        })
    }

    fn upsert_product(&self, product: Product) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(map)?;
            sqlx::query(
                "INSERT INTO forge_products
                    (id, title, title_i18n, icon, sort, home_path, menu_mode,
                     created_at, updated_at)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$8)
                 ON CONFLICT (id) DO UPDATE SET
                    title=EXCLUDED.title,
                    title_i18n=EXCLUDED.title_i18n,
                    icon=EXCLUDED.icon,
                    sort=EXCLUDED.sort,
                    home_path=EXCLUDED.home_path,
                    menu_mode=EXCLUDED.menu_mode,
                    updated_at=EXCLUDED.updated_at",
            )
            .bind(&product.id)
            .bind(&product.title)
            .bind(json!(product.title_i18n))
            .bind(&product.icon)
            .bind(product.sort)
            .bind(&product.home_path)
            .bind(match product.menu_mode {
                ProductMenuMode::All => "all",
                ProductMenuMode::Explicit => "explicit",
            })
            .bind(forge_auth::unix_now() as i64)
            .execute(&mut *tx)
            .await
            .map_err(map)?;

            sqlx::query("DELETE FROM forge_product_apps WHERE product_id=$1")
                .bind(&product.id)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            for app in &product.apps {
                sqlx::query(
                    "INSERT INTO forge_product_apps (product_id, app_key) VALUES ($1,$2)",
                )
                .bind(&product.id)
                .bind(app)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            }

            sqlx::query("DELETE FROM forge_product_features WHERE product_id=$1")
                .bind(&product.id)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            for feature in &product.features {
                sqlx::query(
                    "INSERT INTO forge_product_features (product_id, feature_id) VALUES ($1,$2)",
                )
                .bind(&product.id)
                .bind(feature)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            }

            sqlx::query("DELETE FROM forge_product_includes WHERE product_id=$1")
                .bind(&product.id)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            for include in &product.includes {
                sqlx::query(
                    "INSERT INTO forge_product_includes (product_id, app_key, disabled)
                     VALUES ($1,$2,$3)",
                )
                .bind(&product.id)
                .bind(&include.app_key)
                .bind(json!(include.disabled))
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            }
            sqlx::query("DELETE FROM forge_product_menu_scope WHERE product_id=$1")
                .bind(&product.id)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            for scope in &product.menu_scope {
                for menu_id in &scope.menu_ids {
                    sqlx::query(
                        "INSERT INTO forge_product_menu_scope (product_id, app_key, menu_id)
                         VALUES ($1,$2,$3)",
                    )
                    .bind(&product.id)
                    .bind(&scope.app_key)
                    .bind(menu_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(map)?;
                }
            }

            sqlx::query(
                "UPDATE forge_product_catalog_version SET version = version + 1 WHERE id = 1",
            )
            .execute(&mut *tx)
            .await
            .map_err(map)?;
            sqlx::query("SELECT pg_notify($1, '1')")
                .bind(crate::product_catalog::PRODUCT_CATALOG_CHANNEL)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            tx.commit().await.map_err(map)?;
            Ok(())
        })
    }

    fn delete_product(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(map)?;
            sqlx::query("DELETE FROM forge_products WHERE id=$1")
                .bind(&id)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            sqlx::query(
                "UPDATE forge_product_catalog_version SET version = version + 1 WHERE id = 1",
            )
            .execute(&mut *tx)
            .await
            .map_err(map)?;
            sqlx::query("SELECT pg_notify($1, '1')")
                .bind(crate::product_catalog::PRODUCT_CATALOG_CHANNEL)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            tx.commit().await.map_err(map)?;
            Ok(())
        })
    }

    fn product_catalog_version(&self) -> CatalogFuture<'_, u64> {
        Box::pin(async move {
            let row = sqlx::query(
                "SELECT version FROM forge_product_catalog_version WHERE id = 1",
            )
            .fetch_one(self.db.pool())
            .await
            .map_err(catalog_db)?;
            Ok(row.get::<i64, _>("version") as u64)
        })
    }

    fn product_in_use(&self, id: String) -> CatalogFuture<'_, bool> {
        Box::pin(async move {
            let row = sqlx::query(
                "SELECT EXISTS(
                    SELECT 1 FROM forge_tenant_products WHERE product_id=$1
                 ) AS used",
            )
            .bind(&id)
            .fetch_one(self.db.pool())
            .await
            .map_err(catalog_db)?;
            Ok(row.get::<bool, _>("used"))
        })
    }
}
