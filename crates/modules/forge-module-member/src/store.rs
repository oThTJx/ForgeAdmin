//! Member identity + session store.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct Member {
    pub id: String,
    pub mobile: Option<String>,
    pub nickname: String,
    pub avatar: String,
    pub status: String,
}

#[async_trait::async_trait]
pub trait MemberStore: Send + Sync {
    async fn get(&self, id: &str) -> Result<Option<Member>, String>;
    async fn find_by_mobile(&self, mobile: &str) -> Result<Option<Member>, String>;
    async fn find_by_social(
        &self,
        provider: &str,
        openid: &str,
    ) -> Result<Option<Member>, String>;
    async fn find_by_unionid(&self, unionid: &str) -> Result<Option<Member>, String>;
    async fn create(&self, mobile: Option<String>, nickname: &str) -> Result<Member, String>;
    async fn bind_social(
        &self,
        member_id: &str,
        provider: &str,
        openid: &str,
        unionid: Option<&str>,
    ) -> Result<(), String>;
    async fn bind_mobile(&self, member_id: &str, mobile: &str) -> Result<Member, String>;
    async fn list_page(&self, start: u64, limit: u64) -> Result<(Vec<Member>, u64), String>;
    async fn issue_session(&self, member_id: &str, ttl: Duration) -> Result<String, String>;
    async fn resolve_session(&self, token: &str) -> Result<Option<Member>, String>;
}

fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub struct MemoryMemberStore {
    members: tokio::sync::Mutex<BTreeMap<String, Member>>,
    by_mobile: tokio::sync::Mutex<BTreeMap<String, String>>,
    social: tokio::sync::Mutex<BTreeMap<(String, String), String>>,
    union: tokio::sync::Mutex<BTreeMap<String, String>>,
    sessions: tokio::sync::Mutex<BTreeMap<String, (String, u64)>>,
}

impl MemoryMemberStore {
    pub fn new() -> Self {
        Self {
            members: tokio::sync::Mutex::new(BTreeMap::new()),
            by_mobile: tokio::sync::Mutex::new(BTreeMap::new()),
            social: tokio::sync::Mutex::new(BTreeMap::new()),
            union: tokio::sync::Mutex::new(BTreeMap::new()),
            sessions: tokio::sync::Mutex::new(BTreeMap::new()),
        }
    }
}

impl Default for MemoryMemberStore {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl MemberStore for MemoryMemberStore {
    async fn get(&self, id: &str) -> Result<Option<Member>, String> {
        Ok(self.members.lock().await.get(id).cloned())
    }

    async fn find_by_mobile(&self, mobile: &str) -> Result<Option<Member>, String> {
        let id = self.by_mobile.lock().await.get(mobile).cloned();
        match id {
            Some(id) => self.get(&id).await,
            None => Ok(None),
        }
    }

    async fn find_by_social(
        &self,
        provider: &str,
        openid: &str,
    ) -> Result<Option<Member>, String> {
        let id = self
            .social
            .lock()
            .await
            .get(&(provider.to_string(), openid.to_string()))
            .cloned();
        match id {
            Some(id) => self.get(&id).await,
            None => Ok(None),
        }
    }

    async fn find_by_unionid(&self, unionid: &str) -> Result<Option<Member>, String> {
        let id = self.union.lock().await.get(unionid).cloned();
        match id {
            Some(id) => self.get(&id).await,
            None => Ok(None),
        }
    }

    async fn create(&self, mobile: Option<String>, nickname: &str) -> Result<Member, String> {
        let id = Uuid::new_v4().to_string();
        let member = Member {
            id: id.clone(),
            mobile: mobile.clone(),
            nickname: nickname.to_string(),
            avatar: String::new(),
            status: "active".into(),
        };
        self.members.lock().await.insert(id.clone(), member.clone());
        if let Some(m) = mobile {
            self.by_mobile.lock().await.insert(m, id);
        }
        Ok(member)
    }

    async fn bind_social(
        &self,
        member_id: &str,
        provider: &str,
        openid: &str,
        unionid: Option<&str>,
    ) -> Result<(), String> {
        self.social.lock().await.insert(
            (provider.to_string(), openid.to_string()),
            member_id.to_string(),
        );
        if let Some(u) = unionid {
            self.union
                .lock()
                .await
                .insert(u.to_string(), member_id.to_string());
        }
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
        let mut g = self.members.lock().await;
        let Some(member) = g.get_mut(member_id) else {
            return Err("member not found".into());
        };
        if let Some(old) = member.mobile.clone() {
            self.by_mobile.lock().await.remove(&old);
        }
        member.mobile = Some(mobile.clone());
        let out = member.clone();
        drop(g);
        self.by_mobile.lock().await.insert(mobile, member_id.to_string());
        Ok(out)
    }

    async fn list_page(&self, start: u64, limit: u64) -> Result<(Vec<Member>, u64), String> {
        let g = self.members.lock().await;
        let total = g.len() as u64;
        let rows: Vec<_> = g
            .values()
            .skip(start as usize)
            .take(limit as usize)
            .cloned()
            .collect();
        Ok((rows, total))
    }

    async fn issue_session(&self, member_id: &str, ttl: Duration) -> Result<String, String> {
        let token = format!("mbr_{}", Uuid::new_v4());
        let exp = unix_now() + ttl.as_secs();
        self.sessions
            .lock()
            .await
            .insert(token_hash(&token), (member_id.to_string(), exp));
        Ok(token)
    }

    async fn resolve_session(&self, token: &str) -> Result<Option<Member>, String> {
        if !token.starts_with("mbr_") {
            return Ok(None);
        }
        let hash = token_hash(token);
        let sess = {
            let g = self.sessions.lock().await;
            g.get(&hash).cloned()
        };
        let Some((member_id, exp)) = sess else {
            return Ok(None);
        };
        if exp < unix_now() {
            self.sessions.lock().await.remove(&hash);
            return Ok(None);
        }
        self.get(&member_id).await
    }
}

pub type SharedMembers = Arc<dyn MemberStore>;

/// Host-provided WeChat code exchange (reads channel vault).
#[async_trait::async_trait]
pub trait WeChatLogin: Send + Sync {
    async fn mnp_login(&self, code: &str) -> Result<(String, Option<String>), String>;
    async fn oa_login(&self, code: &str) -> Result<(String, Option<String>), String>;
}

pub struct WeChatLoginSlot(pub Arc<dyn WeChatLogin>);

/// Dev fallback when host does not bind a WeChatLogin.
pub struct DevWeChatLogin;

#[async_trait::async_trait]
impl WeChatLogin for DevWeChatLogin {
    async fn mnp_login(&self, code: &str) -> Result<(String, Option<String>), String> {
        Ok((format!("dev_mnp_{code}"), None))
    }

    async fn oa_login(&self, code: &str) -> Result<(String, Option<String>), String> {
        Ok((format!("dev_oa_{code}"), None))
    }
}

pub type SharedWeChatLogin = Arc<dyn WeChatLogin>;

/// Fallback SMS transport that only logs (used when host forgets to bind).
pub struct LogMemberSms;

impl forge_module_messaging_api::SmsTransport for LogMemberSms {
    fn send<'a>(
        &'a self,
        to: &'a str,
        body: &'a str,
    ) -> forge_module_messaging_api::MsgFuture<'a, ()> {
        Box::pin(async move {
            tracing::info!(target: "forge.member.sms", %to, %body, "member sms (log transport)");
            Ok(())
        })
    }
}

/// Short-lived SMS login codes (hashed at rest in-process).
pub struct SmsCodeStore {
    codes: tokio::sync::Mutex<BTreeMap<String, (String, u64)>>,
}

impl SmsCodeStore {
    pub fn new() -> Self {
        Self {
            codes: tokio::sync::Mutex::new(BTreeMap::new()),
        }
    }

    pub async fn put(&self, mobile: &str, code: &str, ttl_secs: u64) {
        let exp = unix_now() + ttl_secs;
        self.codes
            .lock()
            .await
            .insert(mobile.to_string(), (token_hash(code), exp));
    }

    pub async fn verify_and_consume(&self, mobile: &str, code: &str) -> bool {
        let mut g = self.codes.lock().await;
        let Some((hash, exp)) = g.remove(mobile) else {
            return false;
        };
        if exp < unix_now() {
            return false;
        }
        hash == token_hash(code)
    }
}

impl Default for SmsCodeStore {
    fn default() -> Self {
        Self::new()
    }
}

pub type SharedSmsCodes = Arc<SmsCodeStore>;

pub fn sms_dry_run() -> bool {
    std::env::var("FORGE_SMS_DRY_RUN")
        .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
        .unwrap_or(true)
}

pub fn oauth_dry_run() -> bool {
    std::env::var("FORGE_OAUTH_DRY_RUN")
        .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
        .unwrap_or(true)
}
