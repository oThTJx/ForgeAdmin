use super::*;

#[async_trait::async_trait]
impl MemberAdmin for PgMemberStore {
    async fn list_page(
        &self,
        start: u64,
        limit: u64,
        q: Option<&str>,
        status: Option<&str>,
        tenant_id: Option<&str>,
    ) -> Result<(Vec<Member>, u64), String> {
        let q = q.map(str::trim).filter(|s| !s.is_empty());
        let status = status.map(str::trim).filter(|s| !s.is_empty());
        let tenant_id = tenant_id.map(str::trim).filter(|s| !s.is_empty());
        let like = q.map(|value| format!("%{value}%"));
        let total: i64 = sqlx::query_scalar(
            r#"SELECT COUNT(*) FROM forge_members
               WHERE ($1::text IS NULL OR status = $1)
                 AND ($3::text IS NULL OR tenant_id = $3)
                 AND (
                   $2::text IS NULL
                   OR id ILIKE $2
                   OR COALESCE(mobile, '') ILIKE $2
                   OR COALESCE(email, '') ILIKE $2
                   OR nickname ILIKE $2
                 )"#,
        )
        .bind(status)
        .bind(like.as_deref())
        .bind(tenant_id)
        .fetch_one(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            r#"SELECT {MEMBER_COLS}
               FROM forge_members
               WHERE ($1::text IS NULL OR status = $1)
                 AND ($3::text IS NULL OR tenant_id = $3)
                 AND (
                   $2::text IS NULL
                   OR id ILIKE $2
                   OR COALESCE(mobile, '') ILIKE $2
                   OR COALESCE(email, '') ILIKE $2
                   OR nickname ILIKE $2
                 )
               ORDER BY created_at DESC
               OFFSET $4 LIMIT $5"#
        )))
        .bind(status)
        .bind(like.as_deref())
        .bind(tenant_id)
        .bind(start as i64)
        .bind(limit as i64)
        .fetch_all(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok((rows.iter().map(map_member).collect(), total as u64))
    }

    async fn list_by_ids(
        &self,
        ids: &[String],
        tenant_id: Option<&str>,
    ) -> Result<Vec<Member>, String> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let tenant_id = tenant_id.map(str::trim).filter(|s| !s.is_empty());
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            r#"SELECT {MEMBER_COLS}
               FROM forge_members
               WHERE id = ANY($1)
                 AND ($2::text IS NULL OR tenant_id = $2)
               ORDER BY created_at DESC"#
        )))
        .bind(ids)
        .bind(tenant_id)
        .fetch_all(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(rows.iter().map(map_member).collect())
    }

    async fn set_status(&self, member_id: &str, status: &str) -> Result<Member, String> {
        let status = status.trim();
        if !matches!(status, "active" | "disabled") {
            return Err(format!("invalid status `{status}`"));
        }
        let n = sqlx::query(
            r#"UPDATE forge_members SET status = $2, updated_at = NOW() WHERE id = $1"#,
        )
        .bind(member_id)
        .bind(status)
        .execute(self.db.pool())
        .await
        .map_err(|e| e.to_string())?
        .rows_affected();
        if n == 0 {
            return Err("member not found".into());
        }
        self.get(member_id)
            .await?
            .ok_or_else(|| "member not found".into())
    }

    async fn set_test_only(&self, member_id: &str, test_only: bool) -> Result<Member, String> {
        sqlx::query("UPDATE forge_members SET test_only = $2, updated_at = NOW() WHERE id = $1")
            .bind(member_id)
            .bind(test_only)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        self.get(member_id)
            .await?
            .ok_or_else(|| "member not found".into())
    }
}
