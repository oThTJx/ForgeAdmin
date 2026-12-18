use async_trait::async_trait;

use super::*;

#[async_trait]
impl ReviewStore for MemoryCommerceStore {
    async fn create_review(
        &self,
        tenant_id: &str,
        member_id: &str,
        order_item_id: &str,
        rating: i32,
        content: &str,
        images: Vec<String>,
    ) -> CommerceResult<Review> {
        if !(1..=5).contains(&rating) || content.trim().is_empty() {
            return Err(CommerceError::Invalid("invalid review".into()));
        }
        if images.len() > 9 {
            return Err(CommerceError::Invalid("too many review images".into()));
        }
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let (product_id, order_id) = state
            .orders
            .values()
            .find_map(|order| {
                order
                    .items
                    .iter()
                    .find(|item| item.id == order_item_id)
                    .map(|item| (item.product_id.clone(), order.order.id.clone()))
            })
            .ok_or(CommerceError::NotFound)?;
        let order = state.orders.get(&order_id).ok_or(CommerceError::NotFound)?;
        if order.order.tenant_id.as_deref() != Some(tenant_id) || order.order.buyer_id != member_id
        {
            return Err(CommerceError::NotFound);
        }
        if order.order.status != "completed" {
            return Err(CommerceError::Conflict(
                "reviews require a completed order".into(),
            ));
        }
        if state
            .reviews
            .values()
            .any(|review| review.order_item_id == order_item_id)
        {
            return Err(CommerceError::Conflict("item already reviewed".into()));
        }
        let now = now_ms();
        let review = Review {
            id: id("rev"),
            product_id,
            order_item_id: order_item_id.to_string(),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            rating,
            content: content.trim().to_string(),
            images,
            status: "pending".into(),
            reply: None,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
        };
        state.reviews.insert(review.id.clone(), review.clone());
        Ok(review)
    }
    async fn list_reviews(
        &self,
        tenant_id: Option<&str>,
        product_id: Option<&str>,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> CommerceResult<Vec<Review>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<Review> = state
            .reviews
            .values()
            .filter(|review| {
                tenant_id
                    .map(|tenant| review.tenant_id == tenant)
                    .unwrap_or(true)
            })
            .filter(|review| {
                product_id
                    .map(|product| review.product_id == product)
                    .unwrap_or(true)
            })
            .filter(|review| status.map(|status| review.status == status).unwrap_or(true))
            .cloned()
            .collect();
        rows.sort_by_key(|review| std::cmp::Reverse(review.created_at_unix_ms));
        let offset = offset.max(0) as usize;
        let limit = if limit <= 0 {
            usize::MAX
        } else {
            limit as usize
        };
        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }
    async fn moderate_review(
        &self,
        review_id: &str,
        status: &str,
        reply: Option<&str>,
    ) -> CommerceResult<Review> {
        if !matches!(status, "approved" | "rejected") {
            return Err(CommerceError::Invalid("invalid review status".into()));
        }
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let review = state
            .reviews
            .get_mut(review_id)
            .ok_or(CommerceError::NotFound)?;
        review.status = status.to_string();
        if let Some(reply) = reply {
            review.reply = Some(reply.trim().to_string());
        }
        review.updated_at_unix_ms = now_ms();
        Ok(review.clone())
    }
}
