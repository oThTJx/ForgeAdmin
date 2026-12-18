use async_trait::async_trait;

use super::*;

#[async_trait]
impl CartStore for MemoryCommerceStore {
    async fn list_cart(
        &self,
        tenant_id: &str,
        buyer_id: &str,
    ) -> CommerceResult<Vec<CartItemView>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<CartItemView> = state
            .cart
            .values()
            .filter(|row| row.tenant_id == tenant_id && row.buyer_id == buyer_id)
            .filter_map(|row| cart_view(&state, row))
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.id.clone()));
        Ok(rows)
    }
    async fn upsert_cart_item(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
        quantity: i32,
    ) -> CommerceResult<CartItemView> {
        if quantity <= 0 || quantity > 9999 {
            return Err(CommerceError::Invalid("invalid cart quantity".into()));
        }
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let Some((product, sku)) = state.products.values().find_map(|view| {
            view.skus
                .iter()
                .find(|sku| sku.id == sku_id)
                .map(|sku| (view.product.clone(), sku.clone()))
        }) else {
            return Err(CommerceError::NotFound);
        };
        if product
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        if product.deleted || product.status != "on_sale" || sku.status != "active" {
            return Err(CommerceError::Conflict("sku is not on sale".into()));
        }
        let merchant_ok = state
            .merchants
            .get(&product.merchant_id)
            .is_some_and(|merchant| merchant.status == "active");
        if !merchant_ok {
            return Err(CommerceError::Conflict("merchant is not active".into()));
        }
        if sku.stock < quantity as i64 {
            return Err(CommerceError::Conflict(format!(
                "insufficient stock for {}",
                sku.code
            )));
        }
        let key = (
            tenant_id.to_string(),
            buyer_id.to_string(),
            sku_id.to_string(),
        );
        if !state.cart.contains_key(&key) && state.cart.len() >= 100 {
            return Err(CommerceError::Conflict("cart is full".into()));
        }
        let now = now_ms();
        let row = state.cart.entry(key).or_insert_with(|| CartRow {
            id: id("cart"),
            tenant_id: tenant_id.to_string(),
            buyer_id: buyer_id.to_string(),
            sku_id: sku_id.to_string(),
            quantity,
            selected: true,
            updated_at_unix_ms: now,
        });
        row.quantity = quantity;
        row.updated_at_unix_ms = now;
        let snapshot = row.clone();
        cart_view(&state, &snapshot).ok_or(CommerceError::NotFound)
    }
    async fn set_cart_selected(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
        selected: bool,
    ) -> CommerceResult<()> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let row = state
            .cart
            .get_mut(&(
                tenant_id.to_string(),
                buyer_id.to_string(),
                sku_id.to_string(),
            ))
            .ok_or(CommerceError::NotFound)?;
        row.selected = selected;
        row.updated_at_unix_ms = now_ms();
        Ok(())
    }
    async fn remove_cart_item(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
    ) -> CommerceResult<()> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        state.cart.remove(&(
            tenant_id.to_string(),
            buyer_id.to_string(),
            sku_id.to_string(),
        ));
        Ok(())
    }
    async fn clear_selected_cart(&self, tenant_id: &str, buyer_id: &str) -> CommerceResult<()> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        state.cart.retain(|_, row| {
            !(row.tenant_id == tenant_id && row.buyer_id == buyer_id && row.selected)
        });
        Ok(())
    }
}
