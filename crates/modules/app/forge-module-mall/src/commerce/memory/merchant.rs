use async_trait::async_trait;

use super::*;

#[async_trait]
impl MerchantStore for MemoryCommerceStore {
    async fn ensure_defaults(&self) -> CommerceResult<()> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        if !state.merchants.contains_key("default") {
            let now = now_ms();
            state.merchants.insert(
                "default".into(),
                Merchant {
                    id: "default".into(),
                    name: "Default merchant".into(),
                    status: "active".into(),
                    contact_name: None,
                    contact_phone: None,
                    commission_bps: 0,
                    currency: default_currency(),
                    tenant_id: None,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                },
            );
        }
        if !state.categories.contains_key("default") {
            let now = now_ms();
            state.categories.insert(
                "default".into(),
                Category {
                    id: "default".into(),
                    parent_id: None,
                    name: "Default".into(),
                    sort: 0,
                    status: "active".into(),
                    tenant_id: None,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                },
            );
        }
        Ok(())
    }
    async fn list_merchants(&self) -> CommerceResult<Vec<Merchant>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut out: Vec<Merchant> = state.merchants.values().cloned().collect();
        out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        Ok(out)
    }
    async fn get_merchant(&self, merchant_id: &str) -> CommerceResult<Option<Merchant>> {
        let state_handle = self.scope_state();
        let found = state_handle
            .lock()
            .expect("commerce")
            .merchants
            .get(merchant_id)
            .cloned();
        Ok(found)
    }
    async fn upsert_merchant(&self, mut merchant: Merchant) -> CommerceResult<Merchant> {
        if merchant.id.trim().is_empty() {
            merchant.id = id("mch");
        }
        if merchant.name.trim().is_empty() {
            return Err(CommerceError::Invalid("merchant name required".into()));
        }
        if !(0..=10_000).contains(&merchant.commission_bps) {
            return Err(CommerceError::Invalid(
                "commission_bps must be 0..=10000".into(),
            ));
        }
        if !matches!(merchant.status.as_str(), "active" | "suspended" | "closed") {
            return Err(CommerceError::Invalid("invalid merchant status".into()));
        }
        merchant.currency = validate_currency(&merchant.currency)?;
        merchant.name = merchant.name.trim().to_string();
        let now = now_ms();
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        if let Some(existing) = state.merchants.get(&merchant.id) {
            if existing.currency != merchant.currency
                && state
                    .products
                    .values()
                    .any(|product| product.product.merchant_id == merchant.id)
            {
                return Err(CommerceError::Conflict(
                    "merchant currency is locked by existing products".into(),
                ));
            }
        }
        merchant.created_at_unix_ms = state
            .merchants
            .get(&merchant.id)
            .map(|m| m.created_at_unix_ms)
            .unwrap_or(now);
        merchant.updated_at_unix_ms = now;
        state
            .merchants
            .insert(merchant.id.clone(), merchant.clone());
        Ok(merchant)
    }
}
