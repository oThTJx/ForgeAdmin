//! Commerce orchestration: single/multi merchant policy on top of a store.

use std::sync::Arc;

use super::*;

#[derive(Clone)]
pub struct MallService {
    store: Arc<dyn CommerceStore>,
    mode: MallMode,
    default_merchant: String,
}

impl MallService {
    pub fn new(store: Arc<dyn CommerceStore>, mode: MallMode, default_merchant: String) -> Self {
        Self {
            store,
            mode,
            default_merchant,
        }
    }

    pub fn store(&self) -> &Arc<dyn CommerceStore> {
        &self.store
    }

    pub fn merchant(&self) -> &dyn MerchantStore {
        self.store.as_ref()
    }

    pub fn catalog(&self) -> &dyn CatalogStore {
        self.store.as_ref()
    }

    pub fn ordering(&self) -> &dyn OrderingStore {
        self.store.as_ref()
    }

    pub fn aftersale(&self) -> &dyn AftersaleStore {
        self.store.as_ref()
    }

    pub fn cart(&self) -> &dyn CartStore {
        self.store.as_ref()
    }

    pub fn marketing(&self) -> &dyn MarketingStore {
        self.store.as_ref()
    }

    pub fn membership(&self) -> &dyn MembershipStore {
        self.store.as_ref()
    }

    pub fn review(&self) -> &dyn ReviewStore {
        self.store.as_ref()
    }

    pub fn settlement(&self) -> &dyn SettlementStore {
        self.store.as_ref()
    }

    pub fn mode(&self) -> MallMode {
        self.mode
    }

    pub fn default_merchant(&self) -> &str {
        &self.default_merchant
    }

    pub async fn ensure_defaults(&self) -> CommerceResult<()> {
        self.store.ensure_defaults().await?;
        if self.mode == MallMode::Single
            && self
                .store
                .get_merchant(&self.default_merchant)
                .await?
                .is_none()
        {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            self.store
                .upsert_merchant(Merchant {
                    id: self.default_merchant.clone(),
                    name: self.default_merchant.clone(),
                    status: "active".into(),
                    contact_name: None,
                    contact_phone: None,
                    commission_bps: 0,
                    currency: default_currency(),
                    tenant_id: None,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                })
                .await?;
        }
        Ok(())
    }

    pub fn product_for_write(&self, mut product: Product) -> CommerceResult<Product> {
        if self.mode == MallMode::Single {
            product.merchant_id = self.default_merchant.clone();
        }
        if product.merchant_id.trim().is_empty() {
            return Err(CommerceError::Invalid("merchant_id required".into()));
        }
        Ok(product)
    }

    pub async fn upsert_product(
        &self,
        product: Product,
        skus: Vec<Sku>,
        actor: &str,
    ) -> CommerceResult<ProductView> {
        let product = self.product_for_write(product)?;
        self.store.upsert_product(product, skus, actor).await
    }

    pub async fn place_order(
        &self,
        mut request: CheckoutRequest,
    ) -> CommerceResult<Vec<OrderView>> {
        let allowed = if self.mode == MallMode::Single {
            Some(self.default_merchant.as_str())
        } else {
            None
        };
        request.checkout_no = request.checkout_no.trim().to_string();
        self.store.place_order(request, allowed).await
    }

    pub async fn list_merchants_for_mode(&self) -> CommerceResult<Vec<Merchant>> {
        let rows = self.store.list_merchants().await?;
        if self.mode == MallMode::Single {
            Ok(rows
                .into_iter()
                .filter(|m| m.id == self.default_merchant)
                .collect())
        } else {
            Ok(rows)
        }
    }

    pub async fn upsert_merchant(&self, merchant: Merchant) -> CommerceResult<Merchant> {
        if self.mode == MallMode::Single && merchant.id != self.default_merchant {
            return Err(CommerceError::Forbidden(
                "single-merchant mode cannot create another merchant".into(),
            ));
        }
        self.store.upsert_merchant(merchant).await
    }
}
