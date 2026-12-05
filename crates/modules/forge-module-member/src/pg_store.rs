//! Postgres-backed member identity + sessions.

use crate::store::{Member, MemberStore};
use forge_data_postgres::PgDatabase;
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn map_member(r: &sqlx::postgres::PgRow) -> Member {
    Member {
        id: r.get("id"),
        mobile: r.get("mobile"),
        nickname: r.get("nickname"),
        avatar: r.get("avatar"),
        status: r.get("status"),
    }
}

pub struct PgMemberStore {
    db: PgDatabase,
}

impl PgMemberStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}

#[async_trait::async_trait]
impl MemberStore for PgMemberStore {
    async fn get(&self, id: &str) -> Result<Option<Member>, String> {
        let row = sqlx::query(
            "SELECT id, mobile, nickname, avatar, status FROM forge_members WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(map_member))
    }

    async fn find_by_mobile(&self, mobile: &str) -> Result<Option<Member>, String> {
        let row = sqlx::query(
            "SELECT id, mobile, nickname, avatar, status FROM forge_members WHERE mobile = $1",
        )
        .bind(mobile)
        .fetch_optional(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(map_member))
    }

    async fn find_by_social(
        &self,
        provider: &str,
        openid: &str,
    ) -> Result<Option<Member>, String> {
        let row = sqlx::query(
            r#"SELECT m.id, m.mobile, m.nickname, m.avatar, m.status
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

    async fn find_by_unionid(&self, unionid: &str) -> Result<Option<Member>, String> {
        let row = sqlx::query(
            r#"SELECT m.id, m.mobile, m.nickname, m.avatar, m.status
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

    async fn create(&self, mobile: Option<String>, nickname: &str) -> Result<Member, String> {
        let id = Uuid::new_v4().to_string();
        sqlx::query(
            r#"INSERT INTO forge_members (id, mobile, nickname, status)
               VALUES ($1, $2, $3, 'active')"#,
        )
        .bind(&id)
        .bind(&mobile)
        .bind(nickname)
        .execute(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(Member {
            id,
            mobile,
            nickname: nickname.to_string(),
            avatar: String::new(),
            status: "active".into(),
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
        let mobile = mobile.trim().to_string();
        if mobile.len() < 6 {
            return Err("invalid mobile".into());
        }
        if let Some(existing) = self.find_by_mobile(&mobile).await? {
            if existing.id != member_id {
                return Err("mobile already bound".into());
            }
            return Ok(existing);
        }
        sqlx::query(
            r#"UPDATE forge_members SET mobile = $2, updated_at = NOW() WHERE id = $1"#,
        )
        .bind(member_id)
        .bind(&mobile)
        .execute(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        self.get(member_id)
            .await?
            .ok_or_else(|| "member not found".into())
    }

    async fn list_page(&self, start: u64, limit: u64) -> Result<(Vec<Member>, u64), String> {
        let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM forge_members")
            .fetch_one(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        let rows = sqlx::query(
            r#"SELECT id, mobile, nickname, avatar, status
               FROM forge_members
               ORDER BY created_at DESC
               OFFSET $1 LIMIT $2"#,
        )
        .bind(start as i64)
        .bind(limit as i64)
        .fetch_all(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok((rows.iter().map(map_member).collect(), total as u64))
    }

    async fn issue_session(&self, member_id: &str, ttl: Duration) -> Result<String, String> {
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
            r#"SELECT m.id, m.mobile, m.nickname, m.avatar, m.status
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
}
