use async_trait::async_trait;

use super::*;

#[async_trait]
impl MarketingStore for PgCommerceStore {
    async fn list_flash_sales(&self) -> CommerceResult<Vec<FlashSale>> {
        let rows = sqlx::query("SELECT * FROM mall_flash_sale ORDER BY created_at_unix_ms DESC")
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let items =
                sqlx::query("SELECT * FROM mall_flash_item WHERE sale_id=$1 ORDER BY sku_id")
                    .bind(row.get::<String, _>("id"))
                    .fetch_all(self.pool())
                    .await
                    .map_err(map_err)?;
            out.push(FlashSale {
                id: row.get("id"),
                name: row.get("name"),
                starts_at_unix_ms: row.get::<i64, _>("starts_at_unix_ms") as u64,
                ends_at_unix_ms: row.get::<i64, _>("ends_at_unix_ms") as u64,
                status: row.get("status"),
                tenant_id: row.get("tenant_id"),
                created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
                updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
                items: items.iter().map(flash_item_from).collect(),
            });
        }
        Ok(out)
    }
    async fn upsert_flash_sale(
        &self,
        mut sale: FlashSale,
        items: Vec<FlashSaleItem>,
    ) -> CommerceResult<FlashSale> {
        sale.name = sale.name.trim().to_string();
        if sale.name.is_empty() {
            return Err(CommerceError::Invalid("flash sale name required".into()));
        }
        if !matches!(sale.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid flash sale status".into()));
        }
        if sale.ends_at_unix_ms != 0 && sale.ends_at_unix_ms <= sale.starts_at_unix_ms {
            return Err(CommerceError::Invalid("invalid flash sale window".into()));
        }
        if items.is_empty() {
            return Err(CommerceError::Invalid("flash sale needs items".into()));
        }
        let now = now_ms();
        if sale.id.is_empty() {
            sale.id = id("flash");
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let existing = sqlx::query("SELECT created_at_unix_ms FROM mall_flash_sale WHERE id=$1")
            .bind(&sale.id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?;
        let created = existing
            .as_ref()
            .map(|row| row.get::<i64, _>("created_at_unix_ms"))
            .unwrap_or(now);
        let existing_items =
            sqlx::query("SELECT sku_id, sold FROM mall_flash_item WHERE sale_id=$1")
                .bind(&sale.id)
                .fetch_all(&mut *tx)
                .await
                .map_err(map_err)?;
        let sold_by_sku: std::collections::BTreeMap<String, i32> = existing_items
            .iter()
            .map(|row| (row.get("sku_id"), row.get("sold")))
            .collect();
        sqlx::query(
            "INSERT INTO mall_flash_sale
             (id,name,starts_at_unix_ms,ends_at_unix_ms,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, starts_at_unix_ms=EXCLUDED.starts_at_unix_ms,
               ends_at_unix_ms=EXCLUDED.ends_at_unix_ms, status=EXCLUDED.status,
               tenant_id=EXCLUDED.tenant_id, updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&sale.id)
        .bind(&sale.name)
        .bind(sale.starts_at_unix_ms as i64)
        .bind(sale.ends_at_unix_ms as i64)
        .bind(&sale.status)
        .bind(&sale.tenant_id)
        .bind(created)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query("DELETE FROM mall_flash_item WHERE sale_id=$1")
            .bind(&sale.id)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        let mut seen = std::collections::BTreeSet::new();
        let mut rows = Vec::with_capacity(items.len());
        for mut item in items {
            if !seen.insert(item.sku_id.clone()) {
                return Err(CommerceError::Conflict(
                    "duplicate sku in flash sale".into(),
                ));
            }
            let exists = sqlx::query("SELECT 1 FROM mall_sku WHERE id=$1")
                .bind(&item.sku_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .is_some();
            if !exists {
                return Err(CommerceError::Invalid("unknown sku".into()));
            }
            if item.price_cents < 0 || item.quota < 0 || item.limit_per_member <= 0 {
                return Err(CommerceError::Invalid("invalid flash item".into()));
            }
            let sold = sold_by_sku.get(&item.sku_id).copied().unwrap_or(0);
            if sold > item.quota {
                return Err(CommerceError::Conflict(
                    "flash quota is below sold quantity".into(),
                ));
            }
            if item.id.is_empty() {
                item.id = id("fli");
            }
            item.sale_id = sale.id.clone();
            item.sold = sold;
            sqlx::query(
                "INSERT INTO mall_flash_item
                 (id,sale_id,sku_id,price_cents,quota,sold,limit_per_member)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)",
            )
            .bind(&item.id)
            .bind(&item.sale_id)
            .bind(&item.sku_id)
            .bind(item.price_cents)
            .bind(item.quota)
            .bind(item.sold)
            .bind(item.limit_per_member)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            rows.push(item);
        }
        tx.commit().await.map_err(map_err)?;
        sale.items = rows;
        sale.created_at_unix_ms = created as u64;
        sale.updated_at_unix_ms = now as u64;
        Ok(sale)
    }
    async fn list_full_reductions(&self) -> CommerceResult<Vec<FullReduction>> {
        let rows =
            sqlx::query("SELECT * FROM mall_full_reduction ORDER BY created_at_unix_ms DESC")
                .fetch_all(self.pool())
                .await
                .map_err(map_err)?;
        Ok(rows.iter().map(full_reduction_from).collect())
    }
    async fn upsert_full_reduction(
        &self,
        mut reduction: FullReduction,
    ) -> CommerceResult<FullReduction> {
        reduction.name = reduction.name.trim().to_string();
        if reduction.name.is_empty() {
            return Err(CommerceError::Invalid("reduction name required".into()));
        }
        if reduction.threshold_cents <= 0 || reduction.discount_cents <= 0 {
            return Err(CommerceError::Invalid(
                "reduction amounts must be > 0".into(),
            ));
        }
        if !matches!(reduction.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid reduction status".into()));
        }
        if reduction.ends_at_unix_ms != 0
            && reduction.ends_at_unix_ms <= reduction.starts_at_unix_ms
        {
            return Err(CommerceError::Invalid("invalid reduction window".into()));
        }
        reduction.currency = validate_currency(&reduction.currency)?;
        let now = now_ms();
        if reduction.id.is_empty() {
            reduction.id = id("full");
        }
        let existing =
            sqlx::query("SELECT created_at_unix_ms FROM mall_full_reduction WHERE id=$1")
                .bind(&reduction.id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_err)?;
        let created = existing
            .as_ref()
            .map(|row| row.get::<i64, _>("created_at_unix_ms"))
            .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_full_reduction
             (id,name,threshold_cents,discount_cents,currency,starts_at_unix_ms,ends_at_unix_ms,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, threshold_cents=EXCLUDED.threshold_cents,
               discount_cents=EXCLUDED.discount_cents, currency=EXCLUDED.currency,
               starts_at_unix_ms=EXCLUDED.starts_at_unix_ms,
               ends_at_unix_ms=EXCLUDED.ends_at_unix_ms, status=EXCLUDED.status,
               tenant_id=EXCLUDED.tenant_id, updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&reduction.id)
        .bind(&reduction.name)
        .bind(reduction.threshold_cents)
        .bind(reduction.discount_cents)
        .bind(&reduction.currency)
        .bind(reduction.starts_at_unix_ms as i64)
        .bind(reduction.ends_at_unix_ms as i64)
        .bind(&reduction.status)
        .bind(&reduction.tenant_id)
        .bind(created)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("reduction name already exists".into())
            }
            other => map_err(other),
        })?;
        let row = sqlx::query("SELECT * FROM mall_full_reduction WHERE id=$1")
            .bind(&reduction.id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(full_reduction_from(&row))
    }
    async fn list_coupons(
        &self,
        tenant_id: Option<&str>,
        include_global: bool,
    ) -> CommerceResult<Vec<Coupon>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_coupon
             WHERE ($1::text IS NULL OR tenant_id=$1 OR ($2::bool AND tenant_id IS NULL))
             ORDER BY created_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(include_global)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(coupon_from).collect())
    }
    async fn upsert_coupon(&self, mut coupon: Coupon) -> CommerceResult<Coupon> {
        coupon.code = coupon.code.trim().to_ascii_uppercase();
        coupon.name = coupon.name.trim().to_string();
        if coupon.code.is_empty() || coupon.name.is_empty() {
            return Err(CommerceError::Invalid(
                "coupon code and name required".into(),
            ));
        }
        if !matches!(coupon.kind.as_str(), "fixed" | "percent") || coupon.value <= 0 {
            return Err(CommerceError::Invalid(
                "invalid coupon kind or value".into(),
            ));
        }
        if coupon.kind == "percent" && coupon.value > 10_000 {
            return Err(CommerceError::Invalid(
                "percent coupon cannot exceed 100%".into(),
            ));
        }
        if !matches!(coupon.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid coupon status".into()));
        }
        coupon.currency = validate_currency(&coupon.currency)?;
        if coupon.ends_at_unix_ms <= coupon.starts_at_unix_ms {
            return Err(CommerceError::Invalid("coupon window is invalid".into()));
        }
        if coupon.total_quota < 0 || coupon.per_member_limit <= 0 {
            return Err(CommerceError::Invalid("coupon quota is invalid".into()));
        }
        let now = now_ms();
        if coupon.id.is_empty() {
            coupon.id = id("cpn");
        }
        let existing =
            sqlx::query("SELECT created_at_unix_ms, used_count FROM mall_coupon WHERE id=$1")
                .bind(&coupon.id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_err)?;
        let (created, used_count) = existing
            .as_ref()
            .map(|row| {
                (
                    row.get::<i64, _>("created_at_unix_ms"),
                    row.get::<i32, _>("used_count"),
                )
            })
            .unwrap_or((now, 0));
        sqlx::query(
            "INSERT INTO mall_coupon
             (id,code,name,kind,value,min_spend_cents,max_discount_cents,
              starts_at_unix_ms,ends_at_unix_ms,total_quota,per_member_limit,used_count,
              status,currency,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)
             ON CONFLICT (id) DO UPDATE SET
               code=EXCLUDED.code, name=EXCLUDED.name, kind=EXCLUDED.kind,
               value=EXCLUDED.value, min_spend_cents=EXCLUDED.min_spend_cents,
               max_discount_cents=EXCLUDED.max_discount_cents,
               starts_at_unix_ms=EXCLUDED.starts_at_unix_ms,
               ends_at_unix_ms=EXCLUDED.ends_at_unix_ms,
               total_quota=EXCLUDED.total_quota,
               per_member_limit=EXCLUDED.per_member_limit,
               status=EXCLUDED.status, currency=EXCLUDED.currency,
               tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&coupon.id)
        .bind(&coupon.code)
        .bind(&coupon.name)
        .bind(&coupon.kind)
        .bind(coupon.value)
        .bind(coupon.min_spend_cents)
        .bind(coupon.max_discount_cents)
        .bind(coupon.starts_at_unix_ms as i64)
        .bind(coupon.ends_at_unix_ms as i64)
        .bind(coupon.total_quota)
        .bind(coupon.per_member_limit)
        .bind(used_count)
        .bind(&coupon.status)
        .bind(&coupon.currency)
        .bind(&coupon.tenant_id)
        .bind(created)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(|err| match err {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("coupon code already exists".into())
            }
            other => map_err(other),
        })?;
        let row = sqlx::query("SELECT * FROM mall_coupon WHERE id=$1")
            .bind(&coupon.id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(coupon_from(&row))
    }
    async fn claim_coupon(
        &self,
        tenant_id: &str,
        member_id: &str,
        code: &str,
    ) -> CommerceResult<CouponClaimView> {
        let code = code.trim().to_ascii_uppercase();
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let coupon_row = sqlx::query(
            "SELECT * FROM mall_coupon
             WHERE code=$1 AND (tenant_id=$2 OR tenant_id IS NULL)
               AND status='active'
             FOR UPDATE",
        )
        .bind(&code)
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        let coupon = coupon_from(&coupon_row);
        let now = now_ms() as u64;
        coupon.discount(coupon.min_spend_cents, now)?;
        if coupon.total_quota > 0 && coupon.used_count >= coupon.total_quota {
            return Err(CommerceError::Conflict("coupon quota exhausted".into()));
        }
        let claimed: i64 = sqlx::query(
            "SELECT COUNT(*)::bigint FROM mall_coupon_claim
             WHERE coupon_id=$1 AND tenant_id=$2 AND member_id=$3",
        )
        .bind(&coupon.id)
        .bind(tenant_id)
        .bind(member_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_err)?
        .get(0);
        if claimed >= coupon.per_member_limit as i64 {
            return Err(CommerceError::Conflict("coupon claim limit reached".into()));
        }
        sqlx::query("UPDATE mall_coupon SET used_count = used_count + 1 WHERE id=$1")
            .bind(&coupon.id)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        let claim = CouponClaim {
            id: id("cc"),
            coupon_id: coupon.id.clone(),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            status: "unused".into(),
            order_id: None,
            claimed_at_unix_ms: now,
            used_at_unix_ms: None,
        };
        sqlx::query(
            "INSERT INTO mall_coupon_claim
             (id,coupon_id,tenant_id,member_id,status,order_id,claimed_at_unix_ms,used_at_unix_ms)
             VALUES ($1,$2,$3,$4,'unused',NULL,$5,NULL)",
        )
        .bind(&claim.id)
        .bind(&claim.coupon_id)
        .bind(&claim.tenant_id)
        .bind(&claim.member_id)
        .bind(claim.claimed_at_unix_ms as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        Ok(CouponClaimView { claim, coupon })
    }
    async fn list_member_coupons(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<Vec<CouponClaimView>> {
        let rows = sqlx::query(
            "SELECT cc.id AS claim_id, cc.coupon_id, cc.tenant_id AS claim_tenant_id,
                    cc.member_id, cc.status AS claim_status, cc.order_id,
                    cc.claimed_at_unix_ms, cc.used_at_unix_ms,
                    c.*
             FROM mall_coupon_claim cc
             JOIN mall_coupon c ON c.id = cc.coupon_id
             WHERE cc.tenant_id=$1 AND cc.member_id=$2
             ORDER BY cc.claimed_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows
            .iter()
            .map(|row| {
                let claim = CouponClaim {
                    id: row.get("claim_id"),
                    coupon_id: row.get("coupon_id"),
                    tenant_id: row.get("claim_tenant_id"),
                    member_id: row.get("member_id"),
                    status: row.get("claim_status"),
                    order_id: row.get("order_id"),
                    claimed_at_unix_ms: row.get::<i64, _>("claimed_at_unix_ms") as u64,
                    used_at_unix_ms: row
                        .get::<Option<i64>, _>("used_at_unix_ms")
                        .map(|value| value as u64),
                };
                CouponClaimView {
                    claim,
                    coupon: coupon_from(row),
                }
            })
            .collect())
    }
    async fn list_group_activities(&self) -> CommerceResult<Vec<GroupActivity>> {
        let rows =
            sqlx::query("SELECT * FROM mall_group_activity ORDER BY created_at_unix_ms DESC")
                .fetch_all(self.pool())
                .await
                .map_err(map_err)?;
        Ok(rows.iter().map(group_activity_from).collect())
    }
    async fn upsert_group_activity(
        &self,
        mut activity: GroupActivity,
    ) -> CommerceResult<GroupActivity> {
        activity.name = activity.name.trim().to_string();
        if activity.name.is_empty() || activity.sku_id.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "group activity needs name and sku".into(),
            ));
        }
        if activity.group_price_cents <= 0
            || activity.required_members < 2
            || activity.limit_per_member <= 0
            || activity.duration_hours <= 0
        {
            return Err(CommerceError::Invalid("invalid group activity".into()));
        }
        if activity.ends_at_unix_ms != 0 && activity.ends_at_unix_ms <= activity.starts_at_unix_ms {
            return Err(CommerceError::Invalid(
                "invalid group activity window".into(),
            ));
        }
        if !matches!(activity.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid(
                "invalid group activity status".into(),
            ));
        }
        let now = now_ms();
        if activity.id.is_empty() {
            activity.id = id("grp");
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let sku_exists = sqlx::query("SELECT 1 FROM mall_sku WHERE id=$1")
            .bind(&activity.sku_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .is_some();
        if !sku_exists {
            return Err(CommerceError::Invalid("unknown sku".into()));
        }
        let created = sqlx::query("SELECT created_at_unix_ms FROM mall_group_activity WHERE id=$1")
            .bind(&activity.id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .map(|row| row.get::<i64, _>("created_at_unix_ms"))
            .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_group_activity
             (id,name,sku_id,group_price_cents,required_members,limit_per_member,duration_hours,
              starts_at_unix_ms,ends_at_unix_ms,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, sku_id=EXCLUDED.sku_id,
               group_price_cents=EXCLUDED.group_price_cents,
               required_members=EXCLUDED.required_members,
               limit_per_member=EXCLUDED.limit_per_member,
               duration_hours=EXCLUDED.duration_hours,
               starts_at_unix_ms=EXCLUDED.starts_at_unix_ms,
               ends_at_unix_ms=EXCLUDED.ends_at_unix_ms,
               status=EXCLUDED.status, tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&activity.id)
        .bind(&activity.name)
        .bind(&activity.sku_id)
        .bind(activity.group_price_cents)
        .bind(activity.required_members)
        .bind(activity.limit_per_member)
        .bind(activity.duration_hours)
        .bind(activity.starts_at_unix_ms as i64)
        .bind(activity.ends_at_unix_ms as i64)
        .bind(&activity.status)
        .bind(&activity.tenant_id)
        .bind(created)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        activity.created_at_unix_ms = created as u64;
        activity.updated_at_unix_ms = now as u64;
        Ok(activity)
    }
    async fn start_group(
        &self,
        tenant_id: &str,
        member_id: &str,
        activity_id: &str,
    ) -> CommerceResult<GroupRecordView> {
        let now = now_ms();
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let activity_row = sqlx::query("SELECT * FROM mall_group_activity WHERE id=$1 FOR UPDATE")
            .bind(activity_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let activity = group_activity_from(&activity_row);
        if activity.status != "active"
            || (activity.starts_at_unix_ms > 0 && now < activity.starts_at_unix_ms as i64)
            || (activity.ends_at_unix_ms > 0 && now > activity.ends_at_unix_ms as i64)
        {
            return Err(CommerceError::Conflict(
                "group activity is not active".into(),
            ));
        }
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        let joined = sqlx::query(
            "SELECT COUNT(*) AS count FROM mall_group_member m
             JOIN mall_group_record r ON r.id = m.record_id
             WHERE m.member_id=$1 AND r.activity_id=$2",
        )
        .bind(member_id)
        .bind(activity_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_err)?
        .get::<i64, _>("count");
        if joined >= activity.limit_per_member as i64 {
            return Err(CommerceError::Conflict("group member limit reached".into()));
        }
        let record_id = id("grec");
        sqlx::query(
            "INSERT INTO mall_group_record
             (id,activity_id,leader_member_id,user_count,required_members,status,
              expire_at_unix_ms,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,1,$4,'in_progress',$5,$6,$6)",
        )
        .bind(&record_id)
        .bind(activity_id)
        .bind(member_id)
        .bind(activity.required_members)
        .bind(now + activity.duration_hours * 3_600_000)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query(
            "INSERT INTO mall_group_member (record_id,member_id,order_id,joined_at_unix_ms)
             VALUES ($1,$2,NULL,$3)",
        )
        .bind(&record_id)
        .bind(member_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        self.group_record(&record_id).await
    }
    async fn join_group(
        &self,
        tenant_id: &str,
        member_id: &str,
        record_id: &str,
    ) -> CommerceResult<GroupRecordView> {
        let now = now_ms();
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let record_row = sqlx::query("SELECT * FROM mall_group_record WHERE id=$1 FOR UPDATE")
            .bind(record_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let mut record = group_record_from(&record_row);
        if record.status == "in_progress" && now > record.expire_at_unix_ms as i64 {
            sqlx::query(
                "UPDATE mall_group_record SET status='failed', updated_at_unix_ms=$2 WHERE id=$1",
            )
            .bind(record_id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            record.status = "failed".into();
        }
        if record.status != "in_progress" {
            return Err(CommerceError::Conflict("group is not joinable".into()));
        }
        let activity_row = sqlx::query("SELECT * FROM mall_group_activity WHERE id=$1")
            .bind(&record.activity_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let activity = group_activity_from(&activity_row);
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        let already =
            sqlx::query("SELECT 1 FROM mall_group_member WHERE record_id=$1 AND member_id=$2")
                .bind(record_id)
                .bind(member_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .is_some();
        if already {
            return Err(CommerceError::Conflict("already joined this group".into()));
        }
        let joined = sqlx::query(
            "SELECT COUNT(*) AS count FROM mall_group_member m
             JOIN mall_group_record r ON r.id = m.record_id
             WHERE m.member_id=$1 AND r.activity_id=$2",
        )
        .bind(member_id)
        .bind(&record.activity_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_err)?
        .get::<i64, _>("count");
        if joined >= activity.limit_per_member as i64 {
            return Err(CommerceError::Conflict("group member limit reached".into()));
        }
        sqlx::query(
            "INSERT INTO mall_group_member (record_id,member_id,order_id,joined_at_unix_ms)
             VALUES ($1,$2,NULL,$3)",
        )
        .bind(record_id)
        .bind(member_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("duplicate") => {
                CommerceError::Conflict("already joined this group".into())
            }
            other => map_err(other),
        })?;
        record.user_count += 1;
        if record.user_count >= record.required_members {
            record.status = "success".into();
        }
        sqlx::query(
            "UPDATE mall_group_record
             SET user_count=$2, status=$3, updated_at_unix_ms=$4 WHERE id=$1",
        )
        .bind(record_id)
        .bind(record.user_count)
        .bind(&record.status)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        self.group_record(record_id).await
    }
    async fn group_record(&self, record_id: &str) -> CommerceResult<GroupRecordView> {
        let now = now_ms();
        sqlx::query(
            "UPDATE mall_group_record SET status='failed', updated_at_unix_ms=$2
             WHERE id=$1 AND status='in_progress' AND expire_at_unix_ms < $2",
        )
        .bind(record_id)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_group_record WHERE id=$1")
            .bind(record_id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        load_group_view(self.pool(), group_record_from(&row)).await
    }
    async fn list_group_records(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
    ) -> CommerceResult<Vec<GroupRecordView>> {
        let now = now_ms();
        sqlx::query(
            "UPDATE mall_group_record SET status='failed', updated_at_unix_ms=$1
             WHERE status='in_progress' AND expire_at_unix_ms < $1",
        )
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        let rows = sqlx::query(
            "SELECT r.* FROM mall_group_record r
             JOIN mall_group_activity a ON a.id = r.activity_id
             WHERE ($1::text IS NULL OR a.tenant_id IS NULL OR a.tenant_id=$1)
               AND ($2::text IS NULL OR EXISTS (
                 SELECT 1 FROM mall_group_member m
                 WHERE m.record_id = r.id AND m.member_id=$2
               ))
             ORDER BY r.created_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(load_group_view(self.pool(), group_record_from(&row)).await?);
        }
        Ok(out)
    }
    async fn claim_group_order(
        &self,
        record_id: &str,
        member_id: &str,
        order_id: &str,
    ) -> CommerceResult<GroupRecordView> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let record_row = sqlx::query("SELECT * FROM mall_group_record WHERE id=$1 FOR UPDATE")
            .bind(record_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let record = group_record_from(&record_row);
        if record.status != "success" {
            return Err(CommerceError::Conflict("group is not successful".into()));
        }
        let member = sqlx::query(
            "SELECT order_id FROM mall_group_member
             WHERE record_id=$1 AND member_id=$2 FOR UPDATE",
        )
        .bind(record_id)
        .bind(member_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        if let Some(existing) = member.get::<Option<String>, _>("order_id") {
            if existing == order_id {
                drop(tx);
                return self.group_record(record_id).await;
            }
            return Err(CommerceError::Conflict(
                "group member already ordered".into(),
            ));
        }
        sqlx::query("UPDATE mall_group_member SET order_id=$3 WHERE record_id=$1 AND member_id=$2")
            .bind(record_id)
            .bind(member_id)
            .bind(order_id)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        self.group_record(record_id).await
    }
    async fn list_bargain_activities(&self) -> CommerceResult<Vec<BargainActivity>> {
        let rows =
            sqlx::query("SELECT * FROM mall_bargain_activity ORDER BY created_at_unix_ms DESC")
                .fetch_all(self.pool())
                .await
                .map_err(map_err)?;
        Ok(rows.iter().map(bargain_activity_from).collect())
    }
    async fn upsert_bargain_activity(
        &self,
        mut activity: BargainActivity,
    ) -> CommerceResult<BargainActivity> {
        activity.name = activity.name.trim().to_string();
        if activity.name.is_empty() || activity.sku_id.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "bargain activity needs name and sku".into(),
            ));
        }
        if activity.first_price_cents < activity.floor_price_cents
            || activity.floor_price_cents < 0
            || activity.min_reduce_cents <= 0
            || activity.max_reduce_cents < activity.min_reduce_cents
            || activity.help_max_count <= 0
            || activity.duration_hours <= 0
        {
            return Err(CommerceError::Invalid("invalid bargain activity".into()));
        }
        if !matches!(activity.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid(
                "invalid bargain activity status".into(),
            ));
        }
        if activity.ends_at_unix_ms != 0 && activity.ends_at_unix_ms <= activity.starts_at_unix_ms {
            return Err(CommerceError::Invalid(
                "invalid bargain activity window".into(),
            ));
        }
        let now = now_ms();
        if activity.id.is_empty() {
            activity.id = id("bgn");
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let sku_exists = sqlx::query("SELECT 1 FROM mall_sku WHERE id=$1")
            .bind(&activity.sku_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .is_some();
        if !sku_exists {
            return Err(CommerceError::Invalid("unknown sku".into()));
        }
        let created =
            sqlx::query("SELECT created_at_unix_ms FROM mall_bargain_activity WHERE id=$1")
                .bind(&activity.id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .map(|row| row.get::<i64, _>("created_at_unix_ms"))
                .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_bargain_activity
             (id,name,sku_id,first_price_cents,floor_price_cents,min_reduce_cents,
              max_reduce_cents,help_max_count,duration_hours,starts_at_unix_ms,ends_at_unix_ms,
              status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, sku_id=EXCLUDED.sku_id,
               first_price_cents=EXCLUDED.first_price_cents,
               floor_price_cents=EXCLUDED.floor_price_cents,
               min_reduce_cents=EXCLUDED.min_reduce_cents,
               max_reduce_cents=EXCLUDED.max_reduce_cents,
               help_max_count=EXCLUDED.help_max_count,
               duration_hours=EXCLUDED.duration_hours,
               starts_at_unix_ms=EXCLUDED.starts_at_unix_ms,
               ends_at_unix_ms=EXCLUDED.ends_at_unix_ms,
               status=EXCLUDED.status, tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&activity.id)
        .bind(&activity.name)
        .bind(&activity.sku_id)
        .bind(activity.first_price_cents)
        .bind(activity.floor_price_cents)
        .bind(activity.min_reduce_cents)
        .bind(activity.max_reduce_cents)
        .bind(activity.help_max_count)
        .bind(activity.duration_hours)
        .bind(activity.starts_at_unix_ms as i64)
        .bind(activity.ends_at_unix_ms as i64)
        .bind(&activity.status)
        .bind(&activity.tenant_id)
        .bind(created)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        activity.created_at_unix_ms = created as u64;
        activity.updated_at_unix_ms = now as u64;
        Ok(activity)
    }
    async fn start_bargain(
        &self,
        tenant_id: &str,
        member_id: &str,
        activity_id: &str,
    ) -> CommerceResult<BargainRecordView> {
        let now = now_ms();
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let activity_row =
            sqlx::query("SELECT * FROM mall_bargain_activity WHERE id=$1 FOR UPDATE")
                .bind(activity_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .ok_or(CommerceError::NotFound)?;
        let activity = bargain_activity_from(&activity_row);
        if activity.status != "active"
            || (activity.starts_at_unix_ms > 0 && now < activity.starts_at_unix_ms as i64)
            || (activity.ends_at_unix_ms > 0 && now > activity.ends_at_unix_ms as i64)
        {
            return Err(CommerceError::Conflict(
                "bargain activity is not active".into(),
            ));
        }
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        let active = sqlx::query(
            "SELECT 1 FROM mall_bargain_record
             WHERE activity_id=$1 AND member_id=$2 AND status IN ('in_progress','success')",
        )
        .bind(activity_id)
        .bind(member_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .is_some();
        if active {
            return Err(CommerceError::Conflict(
                "member already has an active bargain".into(),
            ));
        }
        let record = BargainRecord {
            id: id("brec"),
            activity_id: activity_id.to_string(),
            member_id: member_id.to_string(),
            current_price_cents: activity.first_price_cents,
            help_count: 0,
            status: "in_progress".into(),
            expire_at_unix_ms: (now + activity.duration_hours * 3_600_000) as u64,
            order_id: None,
            created_at_unix_ms: now as u64,
            updated_at_unix_ms: now as u64,
        };
        sqlx::query(
            "INSERT INTO mall_bargain_record
             (id,activity_id,member_id,current_price_cents,help_count,status,
              expire_at_unix_ms,order_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,NULL,$8,$8)",
        )
        .bind(&record.id)
        .bind(&record.activity_id)
        .bind(&record.member_id)
        .bind(record.current_price_cents)
        .bind(record.help_count)
        .bind(&record.status)
        .bind(record.expire_at_unix_ms as i64)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        load_bargain_view(self.pool(), record).await
    }
    async fn help_bargain(
        &self,
        tenant_id: &str,
        helper_member_id: &str,
        record_id: &str,
    ) -> CommerceResult<BargainRecordView> {
        let now = now_ms();
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let record_row = sqlx::query("SELECT * FROM mall_bargain_record WHERE id=$1 FOR UPDATE")
            .bind(record_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let mut record = bargain_record_from(&record_row);
        if record.status == "in_progress" && now > record.expire_at_unix_ms as i64 {
            sqlx::query(
                "UPDATE mall_bargain_record SET status='failed', updated_at_unix_ms=$2 WHERE id=$1",
            )
            .bind(record_id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            record.status = "failed".into();
        }
        if record.status != "in_progress" {
            return Err(CommerceError::Conflict("bargain is not in progress".into()));
        }
        if record.member_id == helper_member_id {
            return Err(CommerceError::Conflict(
                "cannot help your own bargain".into(),
            ));
        }
        let activity_row = sqlx::query("SELECT * FROM mall_bargain_activity WHERE id=$1")
            .bind(&record.activity_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let activity = bargain_activity_from(&activity_row);
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        if record.help_count >= activity.help_max_count {
            return Err(CommerceError::Conflict("bargain help limit reached".into()));
        }
        let reduce = bargain_reduce_amount(record_id, helper_member_id, &activity)
            .min(record.current_price_cents - activity.floor_price_cents);
        if reduce <= 0 {
            return Err(CommerceError::Conflict(
                "bargain already at floor price".into(),
            ));
        }
        sqlx::query(
            "INSERT INTO mall_bargain_help
             (id,record_id,helper_member_id,reduce_cents,created_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(id("bhlp"))
        .bind(record_id)
        .bind(helper_member_id)
        .bind(reduce)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("duplicate") => {
                CommerceError::Conflict("already helped this bargain".into())
            }
            other => map_err(other),
        })?;
        record.current_price_cents -= reduce;
        record.help_count += 1;
        if record.current_price_cents <= activity.floor_price_cents {
            record.current_price_cents = activity.floor_price_cents;
            record.status = "success".into();
        }
        record.updated_at_unix_ms = now as u64;
        sqlx::query(
            "UPDATE mall_bargain_record
             SET current_price_cents=$2, help_count=$3, status=$4, updated_at_unix_ms=$5
             WHERE id=$1",
        )
        .bind(record_id)
        .bind(record.current_price_cents)
        .bind(record.help_count)
        .bind(&record.status)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        load_bargain_view(self.pool(), record).await
    }
    async fn bargain_record(&self, record_id: &str) -> CommerceResult<BargainRecordView> {
        let now = now_ms();
        sqlx::query(
            "UPDATE mall_bargain_record SET status='failed', updated_at_unix_ms=$2
             WHERE id=$1 AND status='in_progress' AND expire_at_unix_ms < $2",
        )
        .bind(record_id)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_bargain_record WHERE id=$1")
            .bind(record_id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        load_bargain_view(self.pool(), bargain_record_from(&row)).await
    }
    async fn list_bargain_records(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
    ) -> CommerceResult<Vec<BargainRecordView>> {
        let now = now_ms();
        sqlx::query(
            "UPDATE mall_bargain_record SET status='failed', updated_at_unix_ms=$1
             WHERE status='in_progress' AND expire_at_unix_ms < $1",
        )
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        let rows = sqlx::query(
            "SELECT r.* FROM mall_bargain_record r
             JOIN mall_bargain_activity a ON a.id = r.activity_id
             WHERE ($1::text IS NULL OR a.tenant_id IS NULL OR a.tenant_id=$1)
               AND ($2::text IS NULL OR r.member_id=$2)
             ORDER BY r.created_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(load_bargain_view(self.pool(), bargain_record_from(&row)).await?);
        }
        Ok(out)
    }
    async fn claim_bargain_order(
        &self,
        record_id: &str,
        member_id: &str,
        order_id: &str,
    ) -> CommerceResult<BargainRecordView> {
        let now = now_ms();
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM mall_bargain_record WHERE id=$1 FOR UPDATE")
            .bind(record_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let record = bargain_record_from(&row);
        if record.member_id != member_id {
            return Err(CommerceError::NotFound);
        }
        if record.status != "success" {
            return Err(CommerceError::Conflict("bargain is not successful".into()));
        }
        if let Some(existing) = record.order_id.as_deref() {
            if existing == order_id {
                drop(tx);
                return self.bargain_record(record_id).await;
            }
            return Err(CommerceError::Conflict("bargain already ordered".into()));
        }
        sqlx::query(
            "UPDATE mall_bargain_record SET order_id=$2, status='ordered', updated_at_unix_ms=$3
             WHERE id=$1",
        )
        .bind(record_id)
        .bind(order_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        self.bargain_record(record_id).await
    }
    async fn list_points_activities(&self) -> CommerceResult<Vec<PointsActivity>> {
        let rows =
            sqlx::query("SELECT * FROM mall_points_activity ORDER BY created_at_unix_ms DESC")
                .fetch_all(self.pool())
                .await
                .map_err(map_err)?;
        Ok(rows.iter().map(points_activity_from).collect())
    }
    async fn upsert_points_activity(
        &self,
        mut activity: PointsActivity,
    ) -> CommerceResult<PointsActivity> {
        activity.name = activity.name.trim().to_string();
        if activity.name.is_empty() || activity.sku_id.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "points activity needs name and sku".into(),
            ));
        }
        if activity.points_cost <= 0
            || activity.stock < 0
            || activity.total_stock <= 0
            || activity.stock > activity.total_stock
            || activity.per_member_limit <= 0
        {
            return Err(CommerceError::Invalid("invalid points activity".into()));
        }
        if !matches!(activity.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid(
                "invalid points activity status".into(),
            ));
        }
        let now = now_ms();
        if activity.id.is_empty() {
            activity.id = id("pts");
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let sku_exists = sqlx::query("SELECT 1 FROM mall_sku WHERE id=$1")
            .bind(&activity.sku_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .is_some();
        if !sku_exists {
            return Err(CommerceError::Invalid("unknown sku".into()));
        }
        let created =
            sqlx::query("SELECT created_at_unix_ms FROM mall_points_activity WHERE id=$1")
                .bind(&activity.id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?
                .map(|row| row.get::<i64, _>("created_at_unix_ms"))
                .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_points_activity
             (id,name,sku_id,points_cost,stock,total_stock,per_member_limit,status,
              tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, sku_id=EXCLUDED.sku_id,
               points_cost=EXCLUDED.points_cost, stock=EXCLUDED.stock,
               total_stock=EXCLUDED.total_stock,
               per_member_limit=EXCLUDED.per_member_limit,
               status=EXCLUDED.status, tenant_id=EXCLUDED.tenant_id,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&activity.id)
        .bind(&activity.name)
        .bind(&activity.sku_id)
        .bind(activity.points_cost)
        .bind(activity.stock)
        .bind(activity.total_stock)
        .bind(activity.per_member_limit)
        .bind(&activity.status)
        .bind(&activity.tenant_id)
        .bind(created)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        activity.created_at_unix_ms = created as u64;
        activity.updated_at_unix_ms = now as u64;
        Ok(activity)
    }
    async fn redeem_points(
        &self,
        tenant_id: &str,
        member_id: &str,
        activity_id: &str,
        checkout_no: &str,
        address: Value,
        remark: Option<String>,
    ) -> CommerceResult<OrderView> {
        if checkout_no.trim().is_empty() {
            return Err(CommerceError::Invalid("checkout_no required".into()));
        }
        let activity_row = sqlx::query("SELECT * FROM mall_points_activity WHERE id=$1")
            .bind(activity_id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let activity = points_activity_from(&activity_row);
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        let order = self
            .place_order(
                CheckoutRequest {
                    checkout_no: checkout_no.to_string(),
                    buyer_id: member_id.to_string(),
                    items: vec![CheckoutLine {
                        sku_id: activity.sku_id.clone(),
                        quantity: 1,
                    }],
                    address,
                    remark,
                    tenant_id: Some(tenant_id.to_string()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: Some(CheckoutPromotion {
                        kind: "points".into(),
                        source_id: activity_id.to_string(),
                        sku_id: activity.sku_id.clone(),
                        unit_price_cents: 0,
                        free_shipping: true,
                    }),
                },
                None,
            )
            .await?
            .into_iter()
            .next()
            .ok_or(CommerceError::NotFound)?;
        if !promotion_order_matches(&order, &activity.sku_id, 0) || order.order.payable_cents != 0 {
            return Err(CommerceError::Conflict(
                "checkout_no already belongs to another order".into(),
            ));
        }
        if !matches!(order.order.status.as_str(), "pending_payment" | "paid") {
            return Err(CommerceError::Conflict(
                "points order is not payable".into(),
            ));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let deduct =
            deduct_points_tx(&mut tx, tenant_id, member_id, activity_id, &order.order.id).await;
        let deducted = match deduct {
            Ok(deducted) => deducted,
            Err(error) => {
                drop(tx);
                let _ = self
                    .cancel_order(&order.order.id, "system:points", Some("points unavailable"))
                    .await;
                return Err(error);
            }
        };
        tx.commit().await.map_err(map_err)?;
        if !deducted {
            return Ok(order);
        }
        let paid = self
            .mark_paid(PaidOrder {
                order_id: order.order.id.clone(),
                provider: "points".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: order.order.payable_cents,
                actor: Some(member_id.to_string()),
            })
            .await;
        match paid {
            Ok(paid) => Ok(paid),
            Err(error) => {
                let _ = restore_points(
                    self.pool(),
                    tenant_id,
                    member_id,
                    activity_id,
                    &order.order.id,
                    activity.points_cost,
                )
                .await;
                let _ = self
                    .cancel_order(
                        &order.order.id,
                        "system:points",
                        Some("points payment failed"),
                    )
                    .await;
                Err(error)
            }
        }
    }
}
