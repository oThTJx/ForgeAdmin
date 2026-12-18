use async_trait::async_trait;

use super::*;

#[async_trait]
impl CartStore for PgCommerceStore {
    async fn list_cart(
        &self,
        tenant_id: &str,
        buyer_id: &str,
    ) -> CommerceResult<Vec<CartItemView>> {
        let rows = sqlx::query(
            "SELECT c.id, c.sku_id, c.quantity, c.selected,
                    s.product_id, s.code AS sku_code, s.spec, s.price_cents, s.stock,
                    s.status AS sku_status, p.title AS product_title, p.status AS product_status,
                    p.deleted AS product_deleted, m.status AS merchant_status
             FROM mall_cart_item c
             JOIN mall_sku s ON s.id = c.sku_id
             JOIN mall_product p ON p.id = s.product_id
             JOIN mall_merchant m ON m.id = s.merchant_id
             WHERE c.tenant_id=$1 AND c.buyer_id=$2
             ORDER BY c.updated_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(buyer_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(cart_view_from).collect())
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
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query(
            "SELECT s.product_id, s.code AS sku_code, s.spec, s.price_cents, s.stock,
                    s.status AS sku_status, p.title AS product_title, p.status AS product_status,
                    p.deleted AS product_deleted, p.tenant_id AS product_tenant,
                    m.status AS merchant_status
             FROM mall_sku s
             JOIN mall_product p ON p.id = s.product_id
             JOIN mall_merchant m ON m.id = s.merchant_id
             WHERE s.id=$1",
        )
        .bind(sku_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        let product_tenant: Option<String> = row.get("product_tenant");
        if product_tenant
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        let product_status: String = row.get("product_status");
        let product_deleted: bool = row.get("product_deleted");
        let sku_status: String = row.get("sku_status");
        let merchant_status: String = row.get("merchant_status");
        if product_deleted || product_status != "on_sale" || sku_status != "active" {
            return Err(CommerceError::Conflict("sku is not on sale".into()));
        }
        if merchant_status != "active" {
            return Err(CommerceError::Conflict("merchant is not active".into()));
        }
        let stock: i64 = row.get("stock");
        if stock < quantity as i64 {
            return Err(CommerceError::Conflict(format!(
                "insufficient stock for {}",
                row.get::<String, _>("sku_code")
            )));
        }
        let existing = sqlx::query(
            "SELECT 1 FROM mall_cart_item WHERE tenant_id=$1 AND buyer_id=$2 AND sku_id=$3",
        )
        .bind(tenant_id)
        .bind(buyer_id)
        .bind(sku_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .is_some();
        if !existing {
            let count: i64 = sqlx::query(
                "SELECT COUNT(*)::bigint FROM mall_cart_item WHERE tenant_id=$1 AND buyer_id=$2",
            )
            .bind(tenant_id)
            .bind(buyer_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_err)?
            .get(0);
            if count >= 100 {
                return Err(CommerceError::Conflict("cart is full".into()));
            }
        }
        let now = now_ms();
        let cart_id: String = sqlx::query(
            "INSERT INTO mall_cart_item
             (id, tenant_id, buyer_id, sku_id, quantity, selected, created_at_unix_ms, updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,TRUE,$6,$6)
             ON CONFLICT (tenant_id, tenant_product_id, buyer_id, sku_id) DO UPDATE SET
               quantity = EXCLUDED.quantity,
               updated_at_unix_ms = EXCLUDED.updated_at_unix_ms
             RETURNING id",
        )
        .bind(id("cart"))
        .bind(tenant_id)
        .bind(buyer_id)
        .bind(sku_id)
        .bind(quantity)
        .bind(now)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_err)?
        .get(0);
        tx.commit().await.map_err(map_err)?;
        Ok(CartItemView {
            id: cart_id,
            sku_id: sku_id.to_string(),
            product_id: row.get("product_id"),
            product_title: row.get("product_title"),
            sku_code: row.get("sku_code"),
            spec: row.get("spec"),
            price_cents: row.get("price_cents"),
            stock,
            quantity,
            selected: true,
            available: true,
        })
    }
    async fn set_cart_selected(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
        selected: bool,
    ) -> CommerceResult<()> {
        let result = sqlx::query(
            "UPDATE mall_cart_item SET selected=$4, updated_at_unix_ms=$5
             WHERE tenant_id=$1 AND buyer_id=$2 AND sku_id=$3",
        )
        .bind(tenant_id)
        .bind(buyer_id)
        .bind(sku_id)
        .bind(selected)
        .bind(now_ms())
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        if result.rows_affected() == 0 {
            return Err(CommerceError::NotFound);
        }
        Ok(())
    }
    async fn remove_cart_item(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
    ) -> CommerceResult<()> {
        sqlx::query("DELETE FROM mall_cart_item WHERE tenant_id=$1 AND buyer_id=$2 AND sku_id=$3")
            .bind(tenant_id)
            .bind(buyer_id)
            .bind(sku_id)
            .execute(self.pool())
            .await
            .map_err(map_err)?;
        Ok(())
    }
    async fn clear_selected_cart(&self, tenant_id: &str, buyer_id: &str) -> CommerceResult<()> {
        sqlx::query(
            "DELETE FROM mall_cart_item WHERE tenant_id=$1 AND buyer_id=$2 AND selected=TRUE",
        )
        .bind(tenant_id)
        .bind(buyer_id)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        Ok(())
    }
}
