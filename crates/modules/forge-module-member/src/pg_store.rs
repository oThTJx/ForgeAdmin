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
        last_login_at: r.try_get("last_login_at").ok(),
    }
}

const MEMBER_COLS: &str =
    "id, mobile, nickname, avatar, status, last_login_at::text AS last_login_at";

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
        let row = sqlx::query(&format!(
            "SELECT {MEMBER_COLS} FROM forge_members WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(map_member))
    }

    async fn find_by_mobile(&self, mobile: &str) -> Result<Option<Member>, String> {
        let row = sqlx::query(&format!(
            "SELECT {MEMBER_COLS} FROM forge_members WHERE mobile = $1"
        ))
        .bind(mobile)
        .fetch_optional(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(map_member))
    }

    async fn find_by_social(&self, provider: &str, openid: &str) -> Result<Option<Member>, String> {
        let row = sqlx::query(
            r#"SELECT m.id, m.mobile, m.nickname, m.avatar, m.status,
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
            r#"SELECT m.id, m.mobile, m.nickname, m.avatar, m.status,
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
            last_login_at: None,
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
        sqlx::query(r#"UPDATE forge_members SET mobile = $2, updated_at = NOW() WHERE id = $1"#)
            .bind(member_id)
            .bind(&mobile)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        self.get(member_id)
            .await?
            .ok_or_else(|| "member not found".into())
    }

    async fn list_page(
        &self,
        start: u64,
        limit: u64,
        q: Option<&str>,
        status: Option<&str>,
    ) -> Result<(Vec<Member>, u64), String> {
        let q = q.map(str::trim).filter(|s| !s.is_empty());
        let status = status.map(str::trim).filter(|s| !s.is_empty());
        let like = q.map(|value| format!("%{value}%"));
        let total: i64 = sqlx::query_scalar(
            r#"SELECT COUNT(*) FROM forge_members
               WHERE ($1::text IS NULL OR status = $1)
                 AND (
                   $2::text IS NULL
                   OR id ILIKE $2
                   OR COALESCE(mobile, '') ILIKE $2
                   OR nickname ILIKE $2
                 )"#,
        )
        .bind(status)
        .bind(like.as_deref())
        .fetch_one(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        let rows = sqlx::query(&format!(
            r#"SELECT {MEMBER_COLS}
               FROM forge_members
               WHERE ($1::text IS NULL OR status = $1)
                 AND (
                   $2::text IS NULL
                   OR id ILIKE $2
                   OR COALESCE(mobile, '') ILIKE $2
                   OR nickname ILIKE $2
                 )
               ORDER BY created_at DESC
               OFFSET $3 LIMIT $4"#
        ))
        .bind(status)
        .bind(like.as_deref())
        .bind(start as i64)
        .bind(limit as i64)
        .fetch_all(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok((rows.iter().map(map_member).collect(), total as u64))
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

/// Durable hashed SMS OTP store (shared across replicas).
pub struct PgSmsCodeStore {
    db: PgDatabase,
}

impl PgSmsCodeStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}

#[async_trait::async_trait]
impl crate::store::SmsCodeRepository for PgSmsCodeStore {
    async fn put(&self, mobile: &str, code: &str, ttl_secs: u64) -> Result<(), String> {
        let exp = unix_now() + ttl_secs as i64;
        sqlx::query(
            r#"INSERT INTO forge_member_sms_codes (mobile, code_hash, expires_at)
               VALUES ($1, $2, to_timestamp($3))
               ON CONFLICT (mobile) DO UPDATE SET
                 code_hash = EXCLUDED.code_hash,
                 expires_at = EXCLUDED.expires_at"#,
        )
        .bind(mobile)
        .bind(token_hash(code))
        .bind(exp)
        .execute(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    async fn verify_and_consume(&self, mobile: &str, code: &str) -> Result<bool, String> {
        let row = sqlx::query(
            r#"DELETE FROM forge_member_sms_codes
               WHERE mobile = $1 AND expires_at > NOW()
               RETURNING code_hash"#,
        )
        .bind(mobile)
        .fetch_optional(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        let Some(r) = row else {
            return Ok(false);
        };
        let hash: String = r.get("code_hash");
        Ok(hash == token_hash(code))
    }
}
