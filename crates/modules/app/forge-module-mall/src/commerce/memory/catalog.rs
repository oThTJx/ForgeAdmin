use async_trait::async_trait;

use super::*;

#[async_trait]
impl CatalogStore for MemoryCommerceStore {
    async fn list_categories(&self) -> CommerceResult<Vec<Category>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut out: Vec<Category> = state.categories.values().cloned().collect();
        out.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.name.cmp(&b.name)));
        Ok(out)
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
        category.name = category.name.trim().to_string();
        let now = now_ms();
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        category.created_at_unix_ms = state
            .categories
            .get(&category.id)
            .map(|c| c.created_at_unix_ms)
            .unwrap_or(now);
        category.updated_at_unix_ms = now;
        state
            .categories
            .insert(category.id.clone(), category.clone());
        Ok(category)
    }
    async fn list_brands(&self) -> CommerceResult<Vec<Brand>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<Brand> = state.brands.values().cloned().collect();
        rows.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.name.cmp(&b.name)));
        Ok(rows)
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
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        if state.brands.values().any(|other| {
            other.id != brand.id && other.name == brand.name && other.tenant_id == brand.tenant_id
        }) {
            return Err(CommerceError::Conflict("brand name already exists".into()));
        }
        if brand.id.is_empty() {
            brand.id = id("brd");
            brand.created_at_unix_ms = now;
        } else if let Some(existing) = state.brands.get(&brand.id) {
            brand.created_at_unix_ms = existing.created_at_unix_ms;
        } else {
            brand.created_at_unix_ms = now;
        }
        brand.updated_at_unix_ms = now;
        state.brands.insert(brand.id.clone(), brand.clone());
        Ok(brand)
    }
    async fn list_freight_templates(&self) -> CommerceResult<Vec<FreightTemplate>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<FreightTemplate> = state.freight_templates.values().cloned().collect();
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(rows)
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
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        if state.freight_templates.values().any(|other| {
            other.id != template.id
                && other.name == template.name
                && other.tenant_id == template.tenant_id
        }) {
            return Err(CommerceError::Conflict(
                "freight template name already exists".into(),
            ));
        }
        if template.id.is_empty() {
            template.id = id("frt");
            template.created_at_unix_ms = now;
        } else if let Some(existing) = state.freight_templates.get(&template.id) {
            template.created_at_unix_ms = existing.created_at_unix_ms;
        } else {
            template.created_at_unix_ms = now;
        }
        template.updated_at_unix_ms = now;
        state
            .freight_templates
            .insert(template.id.clone(), template.clone());
        Ok(template)
    }
    async fn list_products(&self, filter: ProductFilter) -> CommerceResult<Vec<ProductView>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let needle = filter.query.as_ref().map(|q| q.to_lowercase());
        let mut out: Vec<ProductView> = state
            .products
            .values()
            .filter(|p| !p.product.deleted)
            .filter(|p| {
                filter
                    .merchant_id
                    .as_deref()
                    .map(|m| p.product.merchant_id == m)
                    .unwrap_or(true)
            })
            .filter(|p| {
                filter
                    .category_id
                    .as_deref()
                    .map(|c| p.product.category_id.as_deref() == Some(c))
                    .unwrap_or(true)
            })
            .filter(|p| {
                filter
                    .status
                    .as_deref()
                    .map(|s| p.product.status == s)
                    .unwrap_or(true)
            })
            .filter(|p| !filter.on_sale_only || p.product.status == "on_sale")
            .filter(|p| {
                !filter.on_sale_only
                    || state
                        .merchants
                        .get(&p.product.merchant_id)
                        .is_some_and(|m| m.status == "active")
            })
            .filter(|p| {
                filter
                    .tenant_id
                    .as_deref()
                    .map(|t| {
                        p.product.tenant_id.as_deref() == Some(t)
                            || (filter.include_global && p.product.tenant_id.is_none())
                    })
                    .unwrap_or(true)
            })
            .filter(|p| {
                needle
                    .as_ref()
                    .map(|q| {
                        p.product.title.to_lowercase().contains(q)
                            || p.product
                                .subtitle
                                .as_deref()
                                .is_some_and(|value| value.to_lowercase().contains(q))
                            || p.product
                                .description
                                .as_deref()
                                .is_some_and(|value| value.to_lowercase().contains(q))
                    })
                    .unwrap_or(true)
            })
            .map(|p| {
                let mut view = p.clone();
                if filter.on_sale_only {
                    view.skus.retain(|sku| sku.status == "active");
                }
                view
            })
            .collect();
        out.sort_by(|a, b| {
            a.product.sort.cmp(&b.product.sort).then_with(|| {
                b.product
                    .created_at_unix_ms
                    .cmp(&a.product.created_at_unix_ms)
            })
        });
        let offset = filter.offset.unwrap_or(0).max(0) as usize;
        let limit = filter.limit.unwrap_or(i64::MAX).max(0) as usize;
        Ok(out.into_iter().skip(offset).take(limit).collect())
    }
    async fn count_products(&self, filter: &ProductFilter) -> CommerceResult<u64> {
        let mut filter = filter.clone();
        filter.limit = None;
        filter.offset = None;
        Ok(self.list_products(filter).await?.len() as u64)
    }
    async fn get_product(&self, product_id: &str) -> CommerceResult<Option<ProductView>> {
        let state_handle = self.scope_state();
        let found = state_handle
            .lock()
            .expect("commerce")
            .products
            .get(product_id)
            .cloned();
        Ok(found)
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
        product.title = product.title.trim().to_string();
        let now = now_ms();
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let merchant = state
            .merchants
            .get(&product.merchant_id)
            .ok_or_else(|| CommerceError::Invalid("unknown merchant".into()))?;
        if merchant.status != "active" {
            return Err(CommerceError::Invalid("merchant is not active".into()));
        }
        if let Some(category) = product.category_id.as_deref() {
            if !state.categories.contains_key(category) {
                return Err(CommerceError::Invalid("unknown category".into()));
            }
        }
        if let Some(brand) = product.brand_id.as_deref() {
            if !state.brands.contains_key(brand) {
                return Err(CommerceError::Invalid("unknown brand".into()));
            }
        }
        if let Some(template) = product.freight_template_id.as_deref() {
            if !state.freight_templates.contains_key(template) {
                return Err(CommerceError::Invalid("unknown freight template".into()));
            }
        }
        let existing = state.products.get(&product.id).cloned();
        product.created_at_unix_ms = existing
            .as_ref()
            .map(|p| p.product.created_at_unix_ms)
            .unwrap_or(now);
        product.updated_at_unix_ms = now;
        product.sales = existing.as_ref().map(|p| p.product.sales).unwrap_or(0);
        product.version = existing
            .as_ref()
            .map(|p| p.product.version + 1)
            .unwrap_or(1);

        let mut seen = std::collections::BTreeSet::new();
        let mut new_skus = Vec::with_capacity(skus.len());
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
            sku.product_id = product.id.clone();
            sku.merchant_id = product.merchant_id.clone();
            let previous = existing
                .as_ref()
                .and_then(|p| p.skus.iter().find(|s| s.id == sku.id));
            sku.created_at_unix_ms = previous.map(|s| s.created_at_unix_ms).unwrap_or(now);
            sku.updated_at_unix_ms = now;
            sku.version = previous.map(|s| s.version + 1).unwrap_or(1);
            let previous_stock = previous.map(|sku| sku.stock).unwrap_or(0);
            if let Some(previous) = previous {
                sku.stock = previous.stock;
                sku.reserved = previous.reserved;
            }
            let delta = sku.stock - previous_stock;
            if delta != 0 {
                state.inventory.push(InventoryLedger {
                    id: id("inv"),
                    sku_id: sku.id.clone(),
                    order_id: None,
                    delta_stock: delta,
                    delta_reserved: 0,
                    reason: if previous.is_some() {
                        "product_edit".into()
                    } else {
                        "product_create".into()
                    },
                    actor: Some(actor.to_string()),
                    created_at_unix_ms: now,
                });
            }
            new_skus.push(sku);
        }
        if new_skus.is_empty() {
            return Err(CommerceError::Invalid(
                "product needs at least one sku".into(),
            ));
        }
        if let Some(existing) = &existing {
            let kept: std::collections::BTreeSet<&str> =
                new_skus.iter().map(|sku| sku.id.as_str()).collect();
            if existing
                .skus
                .iter()
                .any(|sku| (sku.reserved > 0 || sku.stock > 0) && !kept.contains(sku.id.as_str()))
            {
                return Err(CommerceError::Conflict(
                    "cannot remove skus with remaining stock or reservations".into(),
                ));
            }
        }
        let view = ProductView {
            product,
            skus: new_skus,
        };
        state.products.insert(view.product.id.clone(), view.clone());
        Ok(view)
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
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let Some((product_id, mut sku)) = state.products.iter().find_map(|(pid, p)| {
            p.skus
                .iter()
                .find(|s| s.id == sku_id)
                .cloned()
                .map(|s| (pid.clone(), s))
        }) else {
            return Err(CommerceError::NotFound);
        };
        let next = sku.stock.saturating_add(delta);
        if next < 0 {
            return Err(CommerceError::Conflict("stock would go negative".into()));
        }
        sku.stock = next;
        sku.version += 1;
        sku.updated_at_unix_ms = now_ms();
        if let Some(view) = state.products.get_mut(&product_id) {
            if let Some(row) = view.skus.iter_mut().find(|s| s.id == sku_id) {
                *row = sku.clone();
            }
        }
        state.inventory.push(InventoryLedger {
            id: id("inv"),
            sku_id: sku_id.into(),
            order_id: None,
            delta_stock: delta,
            delta_reserved: 0,
            reason: reason.into(),
            actor: Some(actor.into()),
            created_at_unix_ms: now_ms(),
        });
        Ok(sku)
    }
}
