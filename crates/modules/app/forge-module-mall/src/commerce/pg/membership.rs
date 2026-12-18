use async_trait::async_trait;

use super::*;

#[async_trait]
impl MembershipStore for PgCommerceStore {
    async fn list_member_levels(&self) -> CommerceResult<Vec<MemberLevel>> {
        let rows = sqlx::query("SELECT * FROM mall_member_level ORDER BY min_growth ASC, name ASC")
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        Ok(rows.iter().map(level_from).collect())
    }
    async fn upsert_member_level(&self, mut level: MemberLevel) -> CommerceResult<MemberLevel> {
        level.name = level.name.trim().to_string();
        if level.name.is_empty() {
            return Err(CommerceError::Invalid("level name required".into()));
        }
        if !(0..=10_000).contains(&level.discount_bps) {
            return Err(CommerceError::Invalid(
                "discount_bps must be 0..=10000".into(),
            ));
        }
        if !matches!(level.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid level status".into()));
        }
        let now = now_ms();
        if level.id.is_empty() {
            level.id = id("lvl");
        }
        let existing = sqlx::query("SELECT created_at_unix_ms FROM mall_member_level WHERE id=$1")
            .bind(&level.id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?;
        let created = existing
            .as_ref()
            .map(|row| row.get::<i64, _>("created_at_unix_ms"))
            .unwrap_or(now);
        sqlx::query(
            "INSERT INTO mall_member_level
             (id,name,min_growth,discount_bps,status,tenant_id,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
             ON CONFLICT (id) DO UPDATE SET
               name=EXCLUDED.name, min_growth=EXCLUDED.min_growth,
               discount_bps=EXCLUDED.discount_bps, status=EXCLUDED.status,
               tenant_id=EXCLUDED.tenant_id, updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&level.id)
        .bind(&level.name)
        .bind(level.min_growth)
        .bind(level.discount_bps)
        .bind(&level.status)
        .bind(&level.tenant_id)
        .bind(created)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("level name already exists".into())
            }
            other => map_err(other),
        })?;
        let row = sqlx::query("SELECT * FROM mall_member_level WHERE id=$1")
            .bind(&level.id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(level_from(&row))
    }
    async fn member_account(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<MemberAccountView> {
        let account = ensure_account(self.pool(), tenant_id, member_id).await?;
        let level = resolve_level(self.pool(), tenant_id, account.growth).await?;
        Ok(MemberAccountView { account, level })
    }
    async fn list_member_accounts(
        &self,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Vec<MemberAccountView>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_member_account
             WHERE ($1::text IS NULL OR tenant_id=$1)
             ORDER BY updated_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let account = MemberAccount {
                tenant_id: row.get("tenant_id"),
                member_id: row.get("member_id"),
                level_id: row.get("level_id"),
                growth: row.get("growth"),
                points: row.get("points"),
                version: row.get::<i64, _>("version") as u64,
                updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
            };
            let level = resolve_level(self.pool(), &account.tenant_id, account.growth).await?;
            out.push(MemberAccountView { account, level });
        }
        Ok(out)
    }
    async fn member_ledger(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<Vec<MemberLedgerEntry>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_member_ledger
             WHERE tenant_id=$1 AND member_id=$2
             ORDER BY created_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows
            .iter()
            .map(|row| MemberLedgerEntry {
                id: row.get("id"),
                tenant_id: row.get("tenant_id"),
                member_id: row.get("member_id"),
                kind: row.get("kind"),
                growth_delta: row.get("growth_delta"),
                points_delta: row.get("points_delta"),
                order_id: row.get("order_id"),
                note: row.get("note"),
                created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
            })
            .collect())
    }
    async fn sign_in(&self, tenant_id: &str, member_id: &str) -> CommerceResult<SigninResult> {
        let now = now_ms();
        let today = day_key(now);
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let since = day_key(now - 30 * 86_400_000);
        let rows = sqlx::query(
            "SELECT day FROM mall_signin_log
             WHERE tenant_id=$1 AND member_id=$2 AND day >= $3",
        )
        .bind(tenant_id)
        .bind(member_id)
        .bind(&since)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        let days: std::collections::BTreeSet<String> =
            rows.iter().map(|row| row.get("day")).collect();
        if days.contains(&today) {
            return Err(CommerceError::Conflict("already signed in today".into()));
        }
        let mut streak = 1i64;
        for offset in 1..=30 {
            let day = day_key(now - offset * 86_400_000);
            if days.contains(&day) {
                streak += 1;
            } else {
                break;
            }
        }
        let points = 5 + streak.min(7);
        sqlx::query(
            "INSERT INTO mall_signin_log
             (id,tenant_id,member_id,day,points,created_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6)",
        )
        .bind(id("sign"))
        .bind(tenant_id)
        .bind(member_id)
        .bind(&today)
        .bind(points)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("already signed in today".into())
            }
            other => map_err(other),
        })?;
        sqlx::query(
            "INSERT INTO mall_member_account (tenant_id, member_id)
             VALUES ($1,$2) ON CONFLICT (tenant_id, tenant_product_id, member_id) DO NOTHING",
        )
        .bind(tenant_id)
        .bind(member_id)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query(
            "UPDATE mall_member_account
             SET points=points+$3, version=version+1, updated_at_unix_ms=$4
             WHERE tenant_id=$1 AND member_id=$2",
        )
        .bind(tenant_id)
        .bind(member_id)
        .bind(points)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query(
            "INSERT INTO mall_member_ledger
             (id,tenant_id,member_id,kind,growth_delta,points_delta,order_id,note,created_at_unix_ms)
             VALUES ($1,$2,$3,'signin',0,$4,NULL,$5,$6)",
        )
        .bind(id("mlg"))
        .bind(tenant_id)
        .bind(member_id)
        .bind(points)
        .bind(format!("streak {streak}"))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        let account = self.member_account(tenant_id, member_id).await?;
        Ok(SigninResult {
            points_awarded: points,
            streak,
            account,
        })
    }
}
