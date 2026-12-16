use super::*;

#[async_trait::async_trait]
impl MemberLookup for PgMemberStore {
    async fn get(&self, id: &str) -> Result<Option<Member>, String> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {MEMBER_COLS} FROM forge_members WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(map_member))
    }

    async fn find_by_identity(
        &self,
        identity: &MemberIdentity,
        tenant_id: &str,
    ) -> Result<Option<Member>, String> {
        let tenant_id = crate::store::require_member_tenant(tenant_id)?;
        let row = match identity {
            MemberIdentity::Email(email) => {
                let query = format!(
                    "SELECT {MEMBER_COLS} FROM forge_members WHERE lower(email) = lower($1) AND tenant_id = $2"
                );
                sqlx::query(sqlx::AssertSqlSafe(query))
                    .bind(email)
                    .bind(&tenant_id)
                    .fetch_optional(self.db.pool())
                    .await
            }
            MemberIdentity::Mobile(mobile) => {
                let query = format!(
                    "SELECT {MEMBER_COLS} FROM forge_members WHERE mobile = $1 AND tenant_id = $2"
                );
                sqlx::query(sqlx::AssertSqlSafe(query))
                    .bind(mobile)
                    .bind(&tenant_id)
                    .fetch_optional(self.db.pool())
                    .await
            }
        }
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(map_member))
    }

    async fn find_by_mobile(
        &self,
        mobile: &str,
        tenant_id: &str,
    ) -> Result<Option<Member>, String> {
        let tenant_id = crate::store::require_member_tenant(tenant_id)?;
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {MEMBER_COLS} FROM forge_members WHERE mobile = $1 AND tenant_id = $2"
        )))
        .bind(mobile)
        .bind(tenant_id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(map_member))
    }

    async fn find_by_social(&self, provider: &str, openid: &str) -> Result<Option<Member>, String> {
        let row = sqlx::query(
            r#"SELECT m.id, m.tenant_id, m.email, m.mobile, m.nickname, m.avatar, m.status, m.test_only,
                      m.last_login_at::text AS last_login_at
               FROM forge_members m
               JOIN forge_member_social_binds b ON b.member_id = m.id
               WHERE b.provider = $1 AND b.openid = $2"#,
        )
        .bind(provider)
        .bind(openid)
        .fetch_optional(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(map_member))
    }

    async fn find_social_by_member(
        &self,
        member_id: &str,
        provider: &str,
    ) -> Result<Option<String>, String> {
        let row = sqlx::query_as::<_, (String,)>(
            r#"SELECT openid
                 FROM forge_member_social_binds
                WHERE member_id = $1 AND provider = $2
                ORDER BY created_at DESC
                LIMIT 1"#,
        )
        .bind(member_id)
        .bind(provider)
        .fetch_optional(self.db.pool())
        .await
        .map_err(|error| error.to_string())?;
        Ok(row.map(|(openid,)| openid))
    }

    async fn find_by_unionid(&self, unionid: &str) -> Result<Option<Member>, String> {
        let row = sqlx::query(
            r#"SELECT m.id, m.tenant_id, m.email, m.mobile, m.nickname, m.avatar, m.status, m.test_only,
                      m.last_login_at::text AS last_login_at
               FROM forge_members m
               JOIN forge_member_social_binds b ON b.member_id = m.id
               WHERE b.unionid = $1
               LIMIT 1"#,
        )
        .bind(unionid)
        .fetch_optional(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(map_member))
    }
}
