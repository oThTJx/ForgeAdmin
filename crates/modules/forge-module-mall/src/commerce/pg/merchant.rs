use async_trait::async_trait;

use super::*;

#[async_trait]
impl MerchantStore for PgCommerceStore {
    async fn ensure_defaults(&self) -> CommerceResult<()> {
        let now = now_ms();
        sqlx::query(
            "INSERT INTO mall_merchant (id,name,status,commission_bps,created_at_unix_ms,updated_at_unix_ms)
             VALUES ('default','Default merchant','active',0,$1,$1)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        sqlx::query(
            "INSERT INTO mall_category (id,name,sort,status,created_at_unix_ms,updated_at_unix_ms)
             VALUES ('default','Default',0,'active',$1,$1)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        Ok(())
    }
    async fn list_merchants(&self) -> CommerceResult<Vec<Merchant>> {
        let rows = sqlx::query("SELECT * FROM mall_merchant ORDER BY name ASC, id ASC")
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        Ok(rows.iter().map(merchant_from).collect())
    }
    async fn get_merchant(&self, merchant_id: &str) -> CommerceResult<Option<Merchant>> {
        let row = sqlx::query("SELECT * FROM mall_merchant WHERE id=$1")
            .bind(merchant_id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?;
        Ok(row.as_ref().map(merchant_from))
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
        merchant.currency = validate_currency(&merchant.currency)?;
        if !matches!(merchant.status.as_str(), "active" | "suspended" | "closed") {
            return Err(CommerceError::Invalid("invalid merchant status".into()));
        }
        merchant.currency = validate_currency(&merchant.currency)?;
        let existing_currency: Option<String> =
            sqlx::query("SELECT currency FROM mall_merchant WHERE id=$1")
                .bind(&merchant.id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_err)?
                .map(|row| row.get("currency"));
        if existing_currency
            .as_deref()
            .is_some_and(|current| current != merchant.currency)
        {
            let products: i64 =
                sqlx::query("SELECT COUNT(*)::bigint FROM mall_product WHERE merchant_id=$1")
                    .bind(&merchant.id)
                    .fetch_one(self.pool())
                    .await
                    .map_err(map_err)?
                    .get(0);
            if products > 0 {
                return Err(CommerceError::Conflict(
                    "merchant currency is locked by existing products".into(),
                ));
            }
        }
        let now = now_ms();
        sqlx::query(
            "INSERT INTO mall_merchant
             (id,name,status,contact_name,contact_phone,commission_bps,currency,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$9)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, status=EXCLUDED.status,
               contact_name=EXCLUDED.contact_name, contact_phone=EXCLUDED.contact_phone,
               commission_bps=EXCLUDED.commission_bps, currency=EXCLUDED.currency,
               tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&merchant.id)
        .bind(merchant.name.trim())
        .bind(&merchant.status)
        .bind(&merchant.contact_name)
        .bind(&merchant.contact_phone)
        .bind(merchant.commission_bps)
        .bind(&merchant.currency)
        .bind(&merchant.tenant_id)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        self.get_merchant(&merchant.id)
            .await?
            .ok_or(CommerceError::NotFound)
    }
}
