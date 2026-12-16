use async_trait::async_trait;

use super::*;

#[async_trait]
impl CatalogStore for PgCommerceStore {
    async fn list_brands(&self) -> CommerceResult<Vec<Brand>> {
        let rows = sqlx::query("SELECT * FROM mall_brand ORDER BY sort ASC, name ASC")
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        Ok(rows.iter().map(brand_from).collect())
    }
    async fn upsert_brand(&self, mut brand: Brand) -> CommerceResult<Brand> {
        brand.name = brand.name.trim().to_string();
        if brand.name.is_empty() {
            return Err(CommerceError::Invalid("brand name required".into()));
        }
        if !matches!(brand.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid brand status".into()));
        }
        let now = now_ms();
        if brand.id.is_empty() {
            brand.id = id("brd");
        }
        let existing = sqlx::query("SELECT created_at_unix_ms FROM mall_brand WHERE id=$1")
            .bind(&brand.id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?;
        let created = existing
            .as_ref()
            .map(|row| row.get::<i64, _>("created_at_unix_ms"))
            .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_brand
             (id,name,logo_url,sort,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, logo_url=EXCLUDED.logo_url, sort=EXCLUDED.sort,
               status=EXCLUDED.status, tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&brand.id)
        .bind(&brand.name)
        .bind(&brand.logo_url)
        .bind(brand.sort)
        .bind(&brand.status)
        .bind(&brand.tenant_id)
        .bind(created)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("brand name already exists".into())
            }
            other => map_err(other),
        })?;
        let row = sqlx::query("SELECT * FROM mall_brand WHERE id=$1")
            .bind(&brand.id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(brand_from(&row))
    }
    async fn list_freight_templates(&self) -> CommerceResult<Vec<FreightTemplate>> {
        let rows = sqlx::query("SELECT * FROM mall_freight_template ORDER BY name ASC")
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        Ok(rows.iter().map(freight_from).collect())
    }
    async fn upsert_freight_template(
        &self,
        mut template: FreightTemplate,
    ) -> CommerceResult<FreightTemplate> {
        template.name = template.name.trim().to_string();
        if template.name.is_empty() {
            return Err(CommerceError::Invalid(
                "freight template name required".into(),
            ));
        }
        if template.base_cents < 0 || template.free_over_cents < 0 {
            return Err(CommerceError::Invalid(
                "freight amounts must be >= 0".into(),
            ));
        }
        if !matches!(template.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid freight status".into()));
        }
        let now = now_ms();
        if template.id.is_empty() {
            template.id = id("frt");
        }
        let existing =
            sqlx::query("SELECT created_at_unix_ms FROM mall_freight_template WHERE id=$1")
                .bind(&template.id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_err)?;
        let created = existing
            .as_ref()
            .map(|row| row.get::<i64, _>("created_at_unix_ms"))
            .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_freight_template
             (id,name,base_cents,free_over_cents,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, base_cents=EXCLUDED.base_cents,
               free_over_cents=EXCLUDED.free_over_cents, status=EXCLUDED.status,
               tenant_id=EXCLUDED.tenant_id, updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&template.id)
        .bind(&template.name)
        .bind(template.base_cents)
        .bind(template.free_over_cents)
        .bind(&template.status)
        .bind(&template.tenant_id)
        .bind(created)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("freight template name already exists".into())
            }
            other => map_err(other),
        })?;
        let row = sqlx::query("SELECT * FROM mall_freight_template WHERE id=$1")
            .bind(&template.id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(freight_from(&row))
    }
    async fn list_categories(&self) -> CommerceResult<Vec<Category>> {
        let rows = sqlx::query("SELECT * FROM mall_category ORDER BY sort ASC, name ASC")
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        Ok(rows.iter().map(category_from).collect())
    }
    async fn upsert_category(&self, mut category: Category) -> CommerceResult<Category> {
        if category.id.trim().is_empty() {
            category.id = id("cat");
        }
        if category.name.trim().is_empty() {
            return Err(CommerceError::Invalid("category name required".into()));
        }
        if !matches!(category.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid category status".into()));
        }
        let now = now_ms();
        sqlx::query(
            "INSERT INTO mall_category
             (id,parent_id,name,sort,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$7)
             ON CONFLICT (id) DO UPDATE SET
               parent_id=EXCLUDED.parent_id, name=EXCLUDED.name, sort=EXCLUDED.sort,
               status=EXCLUDED.status, tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&category.id)
        .bind(&category.parent_id)
        .bind(category.name.trim())
        .bind(category.sort)
        .bind(&category.status)
        .bind(&category.tenant_id)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_category WHERE id=$1")
            .bind(&category.id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(category_from(&row))
    }
    async fn list_products(&self, filter: ProductFilter) -> CommerceResult<Vec<ProductView>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_product
             WHERE deleted = FALSE
               AND ($1::text IS NULL OR merchant_id = $1)
               AND ($2::text IS NULL OR category_id = $2)
               AND ($3::text IS NULL OR status = $3)
               AND ($4::text IS NULL OR title ILIKE '%' || $4 || '%'
                    OR COALESCE(subtitle, '') ILIKE '%' || $4 || '%'
                    OR COALESCE(description, '') ILIKE '%' || $4 || '%')
               AND ($5::text IS NULL OR tenant_id = $5 OR ($7::bool AND tenant_id IS NULL))
               AND ($6::bool = FALSE OR status = 'on_sale')
               AND ($6::bool = FALSE OR EXISTS (
                   SELECT 1 FROM mall_merchant m
                   WHERE m.id = merchant_id AND m.status = 'active'
               ))
             ORDER BY sort ASC, created_at_unix_ms DESC
             LIMIT $8 OFFSET $9",
        )
        .bind(&filter.merchant_id)
        .bind(&filter.category_id)
        .bind(&filter.status)
        .bind(&filter.query)
        .bind(&filter.tenant_id)
        .bind(filter.on_sale_only)
        .bind(filter.include_global)
        .bind(filter.limit.unwrap_or(i64::MAX))
        .bind(filter.offset.unwrap_or(0))
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let product = product_from(&row);
            let skus = sqlx::query(
                "SELECT * FROM mall_sku
                 WHERE product_id=$1 AND ($2::bool = FALSE OR status = 'active')
                 ORDER BY code ASC",
            )
            .bind(&product.id)
            .bind(filter.on_sale_only)
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
            out.push(ProductView {
                product,
                skus: skus.iter().map(sku_from).collect(),
            });
        }
        Ok(out)
    }
    async fn count_products(&self, filter: &ProductFilter) -> CommerceResult<u64> {
        let row = sqlx::query(
            "SELECT COUNT(*)::bigint AS total FROM mall_product
             WHERE deleted = FALSE
               AND ($1::text IS NULL OR merchant_id = $1)
               AND ($2::text IS NULL OR category_id = $2)
               AND ($3::text IS NULL OR status = $3)
               AND ($4::text IS NULL OR title ILIKE '%' || $4 || '%'
                    OR COALESCE(subtitle, '') ILIKE '%' || $4 || '%'
                    OR COALESCE(description, '') ILIKE '%' || $4 || '%')
               AND ($5::text IS NULL OR tenant_id = $5 OR ($7::bool AND tenant_id IS NULL))
               AND ($6::bool = FALSE OR status = 'on_sale')
               AND ($6::bool = FALSE OR EXISTS (
                   SELECT 1 FROM mall_merchant m
                   WHERE m.id = merchant_id AND m.status = 'active'
               ))",
        )
        .bind(&filter.merchant_id)
        .bind(&filter.category_id)
        .bind(&filter.status)
        .bind(&filter.query)
        .bind(&filter.tenant_id)
        .bind(filter.on_sale_only)
        .bind(filter.include_global)
        .fetch_one(self.pool())
        .await
        .map_err(map_err)?;
        Ok(row.get::<i64, _>("total") as u64)
    }
    async fn get_product(&self, product_id: &str) -> CommerceResult<Option<ProductView>> {
        let row = sqlx::query("SELECT * FROM mall_product WHERE id=$1 AND deleted=FALSE")
            .bind(product_id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let product = product_from(&row);
        let skus = sqlx::query("SELECT * FROM mall_sku WHERE product_id=$1 ORDER BY code ASC")
            .bind(product_id)
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        Ok(Some(ProductView {
            product,
            skus: skus.iter().map(sku_from).collect(),
        }))
    }
    async fn upsert_product(
        &self,
        mut product: Product,
        skus: Vec<Sku>,
        actor: &str,
    ) -> CommerceResult<ProductView> {
        if product.id.trim().is_empty() {
            product.id = id("prd");
        }
        if product.title.trim().is_empty() {
            return Err(CommerceError::Invalid("product title required".into()));
        }
        if !matches!(
            product.status.as_str(),
            "draft" | "on_sale" | "off_sale" | "archived"
        ) {
            return Err(CommerceError::Invalid("invalid product status".into()));
        }
        if !(0..=10_000).contains(&product.tax_bps) {
            return Err(CommerceError::Invalid("tax_bps must be 0..=10000".into()));
        }
        if skus.is_empty() {
            return Err(CommerceError::Invalid(
                "product needs at least one sku".into(),
            ));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let merchant = sqlx::query("SELECT status FROM mall_merchant WHERE id=$1")
            .bind(&product.merchant_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?;
        match merchant {
            Some(row) if row.get::<String, _>("status") == "active" => {}
            Some(_) => return Err(CommerceError::Invalid("merchant is not active".into())),
            None => return Err(CommerceError::Invalid("unknown merchant".into())),
        }
        if let Some(category) = &product.category_id {
            let exists = sqlx::query("SELECT 1 FROM mall_category WHERE id=$1")
                .bind(category)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .is_some();
            if !exists {
                return Err(CommerceError::Invalid("unknown category".into()));
            }
        }
        if let Some(brand) = &product.brand_id {
            let exists = sqlx::query("SELECT 1 FROM mall_brand WHERE id=$1")
                .bind(brand)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .is_some();
            if !exists {
                return Err(CommerceError::Invalid("unknown brand".into()));
            }
        }
        if let Some(template) = &product.freight_template_id {
            let exists = sqlx::query("SELECT 1 FROM mall_freight_template WHERE id=$1")
                .bind(template)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .is_some();
            if !exists {
                return Err(CommerceError::Invalid("unknown freight template".into()));
            }
        }
        let now = now_ms();
        let existing =
            sqlx::query("SELECT version, created_at_unix_ms, sales FROM mall_product WHERE id=$1")
                .bind(&product.id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?;
        let (version, created, sales) = existing
            .as_ref()
            .map(|r| {
                (
                    r.get::<i64, _>("version") + 1,
                    r.get::<i64, _>("created_at_unix_ms"),
                    r.get::<i64, _>("sales"),
                )
            })
            .unwrap_or((1, now, 0));
        let images = serde_json::to_value(&product.images).unwrap_or_else(|_| Value::Array(vec![]));
        sqlx::query(
            "INSERT INTO mall_product
             (id,merchant_id,category_id,brand_id,freight_template_id,title,subtitle,description,images,status,sort,sales,tax_bps,tenant_id,deleted,version,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,FALSE,$16,$17)
             ON CONFLICT (id) DO UPDATE SET
               merchant_id=EXCLUDED.merchant_id, category_id=EXCLUDED.category_id,
               brand_id=EXCLUDED.brand_id, freight_template_id=EXCLUDED.freight_template_id,
               title=EXCLUDED.title, subtitle=EXCLUDED.subtitle, description=EXCLUDED.description,
               images=EXCLUDED.images, status=EXCLUDED.status, sort=EXCLUDED.sort,
               tax_bps=EXCLUDED.tax_bps, tenant_id=EXCLUDED.tenant_id, version=EXCLUDED.version,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&product.id)
        .bind(&product.merchant_id)
        .bind(&product.category_id)
        .bind(&product.brand_id)
        .bind(&product.freight_template_id)
        .bind(product.title.trim())
        .bind(&product.subtitle)
        .bind(&product.description)
        .bind(images)
        .bind(&product.status)
        .bind(product.sort)
        .bind(sales)
        .bind(product.tax_bps)
        .bind(&product.tenant_id)
        .bind(version)
        .bind(created)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;

        let mut seen = std::collections::BTreeSet::new();
        let mut kept = Vec::with_capacity(skus.len());
        for mut sku in skus {
            if sku.code.trim().is_empty() {
                return Err(CommerceError::Invalid("sku code required".into()));
            }
            if !seen.insert(sku.code.clone()) {
                return Err(CommerceError::Conflict("duplicate sku code".into()));
            }
            if sku.price_cents < 0 || sku.stock < 0 || sku.reserved < 0 {
                return Err(CommerceError::Invalid("invalid sku price/stock".into()));
            }
            if !matches!(sku.status.as_str(), "active" | "disabled") {
                return Err(CommerceError::Invalid("invalid sku status".into()));
            }
            if sku.id.trim().is_empty() {
                sku.id = id("sku");
            }
            let existing = sqlx::query(
                "SELECT version, created_at_unix_ms, reserved, stock
                 FROM mall_sku WHERE id=$1 FOR UPDATE",
            )
            .bind(&sku.id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?;
            let (version, created, reserved, previous_stock) = existing
                .as_ref()
                .map(|r| {
                    (
                        r.get::<i64, _>("version") + 1,
                        r.get::<i64, _>("created_at_unix_ms"),
                        r.get::<i64, _>("reserved"),
                        r.get::<i64, _>("stock"),
                    )
                })
                .unwrap_or((1, now, 0, 0));
            if existing.is_some() {
                sku.stock = previous_stock;
            }
            let spec = serde_json::to_value(&sku.spec).unwrap_or(Value::Null);
            sqlx::query(
                "INSERT INTO mall_sku
                 (id,product_id,merchant_id,code,spec,price_cents,compare_at_cents,cost_cents,stock,reserved,status,version,created_at_unix_ms,updated_at_unix_ms)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
                 ON CONFLICT (id) DO UPDATE SET
                   code=EXCLUDED.code, spec=EXCLUDED.spec, price_cents=EXCLUDED.price_cents,
                   compare_at_cents=EXCLUDED.compare_at_cents, cost_cents=EXCLUDED.cost_cents,
                   stock=EXCLUDED.stock, status=EXCLUDED.status, version=EXCLUDED.version,
                   updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
            )
            .bind(&sku.id)
            .bind(&product.id)
            .bind(&product.merchant_id)
            .bind(sku.code.trim())
            .bind(spec)
            .bind(sku.price_cents)
            .bind(sku.compare_at_cents)
            .bind(sku.cost_cents)
            .bind(sku.stock)
            .bind(reserved)
            .bind(&sku.status)
            .bind(version)
            .bind(created)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(|err| match err {
                sqlx::Error::Database(db) if db.message().contains("unique") => {
                    CommerceError::Conflict("duplicate sku code".into())
                }
                other => map_err(other),
            })?;
            let delta = sku.stock - previous_stock;
            if delta != 0 {
                sqlx::query(
                    "INSERT INTO mall_inventory_ledger
                     (id,sku_id,order_id,delta_stock,delta_reserved,reason,actor,created_at_unix_ms)
                     VALUES ($1,$2,NULL,$3,0,$4,$5,$6)",
                )
                .bind(id("inv"))
                .bind(&sku.id)
                .bind(delta)
                .bind(if existing.is_some() {
                    "product_edit"
                } else {
                    "product_create"
                })
                .bind(actor)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            }
            kept.push(sku.id.clone());
        }
        let reserved = sqlx::query(
            "SELECT id FROM mall_sku
             WHERE product_id=$1 AND (reserved > 0 OR stock > 0)
               AND NOT (id = ANY($2))",
        )
        .bind(&product.id)
        .bind(&kept)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        if !reserved.is_empty() {
            return Err(CommerceError::Conflict(
                "cannot remove skus with remaining stock or reservations".into(),
            ));
        }
        sqlx::query("DELETE FROM mall_sku WHERE product_id=$1 AND NOT (id = ANY($2))")
            .bind(&product.id)
            .bind(&kept)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        self.get_product(&product.id)
            .await?
            .ok_or(CommerceError::NotFound)
    }
    async fn adjust_stock(
        &self,
        sku_id: &str,
        delta: i64,
        reason: &str,
        actor: &str,
    ) -> CommerceResult<Sku> {
        if delta == 0 {
            return Err(CommerceError::Invalid("delta must be non-zero".into()));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let res = sqlx::query(
            "UPDATE mall_sku SET stock = stock + $1, version=version+1, updated_at_unix_ms=$2
             WHERE id=$3 AND stock + $1 >= 0",
        )
        .bind(delta)
        .bind(now_ms())
        .bind(sku_id)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        if res.rows_affected() == 0 {
            return Err(CommerceError::Conflict(
                "stock would go negative or sku missing".into(),
            ));
        }
        sqlx::query(
            "INSERT INTO mall_inventory_ledger
             (id,sku_id,order_id,delta_stock,delta_reserved,reason,actor,created_at_unix_ms)
             VALUES ($1,$2,NULL,$3,0,$4,$5,$6)",
        )
        .bind(id("inv"))
        .bind(sku_id)
        .bind(delta)
        .bind(reason)
        .bind(actor)
        .bind(now_ms())
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_sku WHERE id=$1")
            .bind(sku_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        Ok(sku_from(&row))
    }
}
