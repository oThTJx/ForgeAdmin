use super::*;

#[async_trait::async_trait]
impl MemberWrites for PgMemberStore {
    async fn create_with_identity(
        &self,
        identity: Option<MemberIdentity>,
        nickname: &str,
        tenant_id: &str,
    ) -> Result<Member, String> {
        let tenant_id = crate::store::require_member_tenant(tenant_id)?;
        if let Some(identity) = identity.as_ref() {
            if self.find_by_identity(identity, &tenant_id).await?.is_some() {
                return Err("identity already bound".into());
            }
        }
        let email = match identity.as_ref() {
            Some(MemberIdentity::Email(email)) => Some(email.as_str()),
            _ => None,
        };
        let mobile = match identity.as_ref() {
            Some(MemberIdentity::Mobile(mobile)) => Some(mobile.as_str()),
            _ => None,
        };
        let id = Uuid::new_v4().to_string();
        sqlx::query(
            r#"INSERT INTO forge_members (id, tenant_id, email, mobile, nickname, status)
               VALUES ($1, $2, $3, $4, $5, 'active')"#,
        )
        .bind(&id)
        .bind(&tenant_id)
        .bind(email)
        .bind(mobile)
        .bind(nickname)
        .execute(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(Member {
            id,
            tenant_id,
            email: email.map(str::to_string),
            mobile: mobile.map(str::to_string),
            nickname: nickname.to_string(),
            avatar: String::new(),
            status: "active".into(),
            last_login_at: None,
            test_only: false,
        })
    }

    async fn bind_social(
        &self,
        member_id: &str,
        provider: &str,
        openid: &str,
        unionid: Option<&str>,
    ) -> Result<(), String> {
        let id = Uuid::new_v4().to_string();
        sqlx::query(
            r#"INSERT INTO forge_member_social_binds (id, member_id, provider, openid, unionid)
               VALUES ($1, $2, $3, $4, $5)
               ON CONFLICT (provider, openid) DO UPDATE SET
                 member_id = EXCLUDED.member_id,
                 unionid = COALESCE(EXCLUDED.unionid, forge_member_social_binds.unionid)"#,
        )
        .bind(&id)
        .bind(member_id)
        .bind(provider)
        .bind(openid)
        .bind(unionid)
        .execute(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    async fn bind_mobile(&self, member_id: &str, mobile: &str) -> Result<Member, String> {
        let identity = MemberIdentity::mobile(mobile)?;
        self.bind_identity(member_id, &identity).await
    }

    async fn bind_identity(
        &self,
        member_id: &str,
        identity: &MemberIdentity,
    ) -> Result<Member, String> {
        let tenant_id = self
            .get(member_id)
            .await?
            .ok_or_else(|| "member not found".to_string())?
            .tenant_id;
        if let Some(existing) = self.find_by_identity(identity, &tenant_id).await? {
            if existing.id != member_id {
                return Err("identity already bound".into());
            }
            return Ok(existing);
        }
        match identity {
            MemberIdentity::Email(email) => {
                sqlx::query(
                    "UPDATE forge_members SET email = $2, updated_at = NOW() WHERE id = $1",
                )
                .bind(member_id)
                .bind(email)
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            }
            MemberIdentity::Mobile(mobile) => {
                sqlx::query(
                    "UPDATE forge_members SET mobile = $2, updated_at = NOW() WHERE id = $1",
                )
                .bind(member_id)
                .bind(mobile)
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            }
        }
        self.get(member_id)
            .await?
            .ok_or_else(|| "member not found".into())
    }

    async fn update_profile(
        &self,
        member_id: &str,
        nickname: Option<String>,
        avatar: Option<String>,
    ) -> Result<Member, String> {
        let current = self
            .get(member_id)
            .await?
            .ok_or_else(|| "member not found".to_string())?;
        let nickname = match nickname {
            Some(n) => {
                let n = n.trim().to_string();
                if n.is_empty() || n.len() > 64 {
                    return Err("invalid nickname".into());
                }
                n
            }
            None => current.nickname,
        };
        let avatar = match avatar {
            Some(a) => {
                if a.len() > 512 {
                    return Err("invalid avatar".into());
                }
                a
            }
            None => current.avatar,
        };
        sqlx::query(
            r#"UPDATE forge_members
               SET nickname = $2, avatar = $3, updated_at = NOW()
               WHERE id = $1"#,
        )
        .bind(member_id)
        .bind(&nickname)
        .bind(&avatar)
        .execute(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        self.get(member_id)
            .await?
            .ok_or_else(|| "member not found".into())
    }
}
