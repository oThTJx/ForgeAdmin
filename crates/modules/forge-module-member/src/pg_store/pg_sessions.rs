use super::*;

#[async_trait::async_trait]
impl MemberSessions for PgMemberStore {
    async fn touch_last_login(&self, member_id: &str) -> Result<(), String> {
        sqlx::query(
            r#"UPDATE forge_members SET last_login_at = NOW(), updated_at = NOW() WHERE id = $1"#,
        )
        .bind(member_id)
        .execute(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    async fn issue_session(&self, member_id: &str, ttl: Duration) -> Result<String, String> {
        let member = self
            .get(member_id)
            .await?
            .ok_or_else(|| "member not found".to_string())?;
        if member.status != "active" {
            return Err("member disabled".into());
        }
        let token = format!("mbr_{}", Uuid::new_v4());
        let exp = unix_now() + ttl.as_secs() as i64;
        sqlx::query(
            r#"INSERT INTO forge_member_sessions (token_hash, member_id, expires_at)
               VALUES ($1, $2, to_timestamp($3))"#,
        )
        .bind(token_hash(&token))
        .bind(member_id)
        .bind(exp)
        .execute(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(token)
    }

    async fn resolve_session(&self, token: &str) -> Result<Option<Member>, String> {
        if !token.starts_with("mbr_") {
            return Ok(None);
        }
        let row = sqlx::query(
            r#"SELECT m.id, m.mobile, m.nickname, m.avatar, m.status,
                      m.last_login_at::text AS last_login_at
               FROM forge_member_sessions s
               JOIN forge_members m ON m.id = s.member_id
               WHERE s.token_hash = $1 AND s.expires_at > NOW()"#,
        )
        .bind(token_hash(token))
        .fetch_optional(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(map_member))
    }

    async fn revoke_sessions(&self, member_id: &str) -> Result<u64, String> {
        let n = sqlx::query("DELETE FROM forge_member_sessions WHERE member_id = $1")
            .bind(member_id)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?
            .rows_affected();
        Ok(n)
    }

    async fn revoke_session_token(&self, token: &str) -> Result<bool, String> {
        if !token.starts_with("mbr_") {
            return Ok(false);
        }
        let n = sqlx::query("DELETE FROM forge_member_sessions WHERE token_hash = $1")
            .bind(token_hash(token))
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?
            .rows_affected();
        Ok(n > 0)
    }
}
