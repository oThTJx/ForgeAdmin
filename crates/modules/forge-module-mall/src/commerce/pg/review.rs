use async_trait::async_trait;

use super::*;

#[async_trait]
impl ReviewStore for PgCommerceStore {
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
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query(
            "SELECT oi.product_id, o.status, o.buyer_id, o.tenant_id
             FROM mall_order_item oi JOIN mall_order o ON o.id = oi.order_id
             WHERE oi.id=$1",
        )
        .bind(order_item_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        let order_tenant: Option<String> = row.get("tenant_id");
        let buyer_id: String = row.get("buyer_id");
        let status: String = row.get("status");
        let product_id: String = row.get("product_id");
        if order_tenant.as_deref() != Some(tenant_id) || buyer_id != member_id {
            return Err(CommerceError::NotFound);
        }
        if status != "completed" {
            return Err(CommerceError::Conflict(
                "reviews require a completed order".into(),
            ));
        }
        let exists = sqlx::query("SELECT 1 FROM mall_review WHERE order_item_id=$1")
            .bind(order_item_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .is_some();
        if exists {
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
            created_at_unix_ms: now as u64,
            updated_at_unix_ms: now as u64,
        };
        sqlx::query(
            "INSERT INTO mall_review
             (id,product_id,order_item_id,tenant_id,member_id,rating,content,images,status,reply,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'pending',NULL,$9,$9)",
        )
        .bind(&review.id)
        .bind(&review.product_id)
        .bind(&review.order_item_id)
        .bind(&review.tenant_id)
        .bind(&review.member_id)
        .bind(review.rating)
        .bind(&review.content)
        .bind(serde_json::to_value(&review.images).unwrap_or_else(|_| Value::Array(vec![])))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|err| match err {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("item already reviewed".into())
            }
            other => map_err(other),
        })?;
        tx.commit().await.map_err(map_err)?;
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
        let rows = sqlx::query(
            "SELECT * FROM mall_review
             WHERE ($1::text IS NULL OR tenant_id=$1)
               AND ($2::text IS NULL OR product_id=$2)
               AND ($3::text IS NULL OR status=$3)
             ORDER BY created_at_unix_ms DESC
             LIMIT $4 OFFSET $5",
        )
        .bind(tenant_id)
        .bind(product_id)
        .bind(status)
        .bind(if limit <= 0 { i64::MAX } else { limit })
        .bind(offset.max(0))
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(review_from).collect())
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
        let row = sqlx::query(
            "UPDATE mall_review SET status=$2, reply=COALESCE($3, reply),
                updated_at_unix_ms=$4
             WHERE id=$1
             RETURNING *",
        )
        .bind(review_id)
        .bind(status)
        .bind(reply)
        .bind(now_ms())
        .fetch_optional(self.pool())
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        Ok(review_from(&row))
    }
}
