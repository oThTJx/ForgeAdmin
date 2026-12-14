//! Member identity + session store.

pub use forge_kernel::oauth_dry_run;

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// Default tenant stamp for C-end registration when the host omits a binding.
pub const DEFAULT_MEMBER_TENANT: &str = forge_kernel::core::SINGLE_TENANT_ID;

/// Require a canonical tenant id (trim + path-safe shape; never invents a default).
pub fn require_member_tenant(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("tenant_required".into());
    }
    forge_kernel::core::validate_tenant_id(trimmed).map_err(|_| "tenant_invalid".to_string())
}

/// Optional real-time tenant registry gate for C-end tenant resolution.
#[async_trait::async_trait]
pub trait MemberTenantGate: Send + Sync {
    async fn tenant_enabled(&self, tenant: &str) -> Result<bool, String>;
}

/// Host policy for resolving the C-end registration / login tenant.
#[derive(Debug, Clone)]
pub struct MemberTenantPolicy {
    pub default_tenant: String,
    /// When set (e.g. `x-forge-tenant`), read that request header.
    pub header_name: Option<String>,
    /// Missing/empty header fails closed when the header feature is on.
    pub header_required: bool,
    /// When non-empty, only these tenant ids are accepted.
    pub allowlist: Vec<String>,
}

impl Default for MemberTenantPolicy {
    fn default() -> Self {
        Self {
            default_tenant: DEFAULT_MEMBER_TENANT.into(),
            header_name: None,
            header_required: false,
            allowlist: Vec::new(),
        }
    }
}

impl MemberTenantPolicy {
    pub fn fixed(default_tenant: impl Into<String>) -> Self {
        Self {
            default_tenant: require_member_tenant(&default_tenant.into())
                .expect("MemberTenantPolicy::fixed requires a non-empty tenant"),
            ..Self::default()
        }
    }
}

/// Resolve the member tenant for a public auth request.
///
/// Errors are stable codes: `tenant_required`, `tenant_not_allowed`.
pub fn resolve_member_tenant(
    policy: &MemberTenantPolicy,
    headers: &http::HeaderMap,
) -> Result<String, String> {
    let from_header = policy.header_name.as_ref().and_then(|name| {
        headers
            .get(name.as_str())
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    });
    let tenant = match from_header {
        Some(value) => require_member_tenant(&value)?,
        None if policy.header_required => return Err("tenant_required".into()),
        None => require_member_tenant(&policy.default_tenant)?,
    };
    if !policy.allowlist.is_empty() && !policy.allowlist.iter().any(|allowed| allowed == &tenant) {
        return Err("tenant_not_allowed".into());
    }
    Ok(tenant)
}

#[derive(Debug, Clone)]
pub struct Member {
    pub id: String,
    /// Isolation key shared with payment / Admin tenant mode.
    pub tenant_id: String,
    pub email: Option<String>,
    pub mobile: Option<String>,
    pub nickname: String,
    pub avatar: String,
    pub status: String,
    pub last_login_at: Option<String>,
    pub test_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemberIdentity {
    Email(String),
    Mobile(String),
}

impl MemberIdentity {
    pub fn email(raw: &str) -> Result<Self, String> {
        crate::verification::VerificationDestination::parse(
            crate::verification::VerificationChannel::Email,
            raw,
        )
        .map(|destination| Self::Email(destination.normalized().to_string()))
        .map_err(|error| error.to_string())
    }

    pub fn mobile(raw: &str) -> Result<Self, String> {
        crate::verification::VerificationDestination::parse(
            crate::verification::VerificationChannel::Sms,
            raw,
        )
        .map(|destination| Self::Mobile(destination.normalized().to_string()))
        .map_err(|error| error.to_string())
    }

    pub fn normalized(&self) -> &str {
        match self {
            Self::Email(value) | Self::Mobile(value) => value,
        }
    }
}

#[async_trait::async_trait]
pub trait MemberStore: Send + Sync {
    async fn get(&self, id: &str) -> Result<Option<Member>, String>;
    /// Lookup within `tenant_id` (C-end login / uniqueness).
    async fn find_by_identity(
        &self,
        identity: &MemberIdentity,
        tenant_id: &str,
    ) -> Result<Option<Member>, String>;
    async fn find_by_mobile(&self, mobile: &str, tenant_id: &str)
        -> Result<Option<Member>, String>;
    async fn find_by_social(&self, provider: &str, openid: &str) -> Result<Option<Member>, String>;
    async fn find_social_by_member(
        &self,
        member_id: &str,
        provider: &str,
    ) -> Result<Option<String>, String>;
    async fn find_by_unionid(&self, unionid: &str) -> Result<Option<Member>, String>;
    async fn create_with_identity(
        &self,
        identity: Option<MemberIdentity>,
        nickname: &str,
        tenant_id: &str,
    ) -> Result<Member, String>;
    async fn bind_social(
        &self,
        member_id: &str,
        provider: &str,
        openid: &str,
        unionid: Option<&str>,
    ) -> Result<(), String>;
    async fn bind_mobile(&self, member_id: &str, mobile: &str) -> Result<Member, String>;
    async fn bind_identity(
        &self,
        member_id: &str,
        identity: &MemberIdentity,
    ) -> Result<Member, String>;
    /// When `tenant_id` is `Some`, only members of that tenant (Admin `required` mode).
    async fn list_page(
        &self,
        start: u64,
        limit: u64,
        q: Option<&str>,
        status: Option<&str>,
        tenant_id: Option<&str>,
    ) -> Result<(Vec<Member>, u64), String>;
    async fn set_status(&self, member_id: &str, status: &str) -> Result<Member, String>;
    async fn set_test_only(&self, member_id: &str, test_only: bool) -> Result<Member, String>;
    async fn touch_last_login(&self, member_id: &str) -> Result<(), String>;
    async fn issue_session(&self, member_id: &str, ttl: Duration) -> Result<String, String>;
    async fn resolve_session(&self, token: &str) -> Result<Option<Member>, String>;
    /// Drop every session for the member (admin revoke / disable).
    async fn revoke_sessions(&self, member_id: &str) -> Result<u64, String>;
    /// Drop one session by bearer token (C-end logout).
    async fn revoke_session_token(&self, token: &str) -> Result<bool, String>;
    async fn update_profile(
        &self,
        member_id: &str,
        nickname: Option<String>,
        avatar: Option<String>,
    ) -> Result<Member, String>;
}

fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn member_matches_list_filter(
    member: &Member,
    q: Option<&str>,
    status: Option<&str>,
    tenant_id: Option<&str>,
) -> bool {
    if let Some(tenant_id) = tenant_id {
        if member.tenant_id != tenant_id {
            return false;
        }
    }
    if let Some(status) = status {
        if member.status != status {
            return false;
        }
    }
    let Some(q) = q else {
        return true;
    };
    let q = q.to_ascii_lowercase();
    if member.id.to_ascii_lowercase().contains(&q) {
        return true;
    }
    if member.nickname.to_ascii_lowercase().contains(&q) {
        return true;
    }
    if member
        .email
        .as_ref()
        .is_some_and(|email| email.to_ascii_lowercase().contains(&q))
    {
        return true;
    }
    member
        .mobile
        .as_ref()
        .is_some_and(|mobile| mobile.to_ascii_lowercase().contains(&q))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub struct MemoryMemberStore {
    members: tokio::sync::Mutex<BTreeMap<String, Member>>,
    /// `(tenant_id, email)` ->member id
    by_email: tokio::sync::Mutex<BTreeMap<(String, String), String>>,
    /// `(tenant_id, mobile)` ->member id
    by_mobile: tokio::sync::Mutex<BTreeMap<(String, String), String>>,
    social: tokio::sync::Mutex<BTreeMap<(String, String), String>>,
    union: tokio::sync::Mutex<BTreeMap<String, String>>,
    sessions: tokio::sync::Mutex<BTreeMap<String, (String, u64)>>,
}

impl MemoryMemberStore {
    pub fn new() -> Self {
        Self {
            members: tokio::sync::Mutex::new(BTreeMap::new()),
            by_email: tokio::sync::Mutex::new(BTreeMap::new()),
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

    async fn find_by_mobile(
        &self,
        mobile: &str,
        tenant_id: &str,
    ) -> Result<Option<Member>, String> {
        let tenant_id = require_member_tenant(tenant_id)?;
        let id = self
            .by_mobile
            .lock()
            .await
            .get(&(tenant_id, mobile.to_string()))
            .cloned();
        match id {
            Some(id) => self.get(&id).await,
            None => Ok(None),
        }
    }

    async fn find_by_identity(
        &self,
        identity: &MemberIdentity,
        tenant_id: &str,
    ) -> Result<Option<Member>, String> {
        let tenant_id = require_member_tenant(tenant_id)?;
        let id = match identity {
            MemberIdentity::Email(email) => self
                .by_email
                .lock()
                .await
                .get(&(tenant_id, email.clone()))
                .cloned(),
            MemberIdentity::Mobile(mobile) => self
                .by_mobile
                .lock()
                .await
                .get(&(tenant_id, mobile.clone()))
                .cloned(),
        };
        match id {
            Some(id) => self.get(&id).await,
            None => Ok(None),
        }
    }

    async fn find_by_social(&self, provider: &str, openid: &str) -> Result<Option<Member>, String> {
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

    async fn find_social_by_member(
        &self,
        member_id: &str,
        provider: &str,
    ) -> Result<Option<String>, String> {
        Ok(self
            .social
            .lock()
            .await
            .iter()
            .find(|((candidate_provider, _), candidate_member)| {
                candidate_provider == provider && candidate_member.as_str() == member_id
            })
            .map(|((_, openid), _)| openid.clone()))
    }

    async fn find_by_unionid(&self, unionid: &str) -> Result<Option<Member>, String> {
        let id = self.union.lock().await.get(unionid).cloned();
        match id {
            Some(id) => self.get(&id).await,
            None => Ok(None),
        }
    }

    async fn create_with_identity(
        &self,
        identity: Option<MemberIdentity>,
        nickname: &str,
        tenant_id: &str,
    ) -> Result<Member, String> {
        let tenant_id = require_member_tenant(tenant_id)?;
        if let Some(identity) = identity.as_ref() {
            if self.find_by_identity(identity, &tenant_id).await?.is_some() {
                return Err("identity already bound".into());
            }
        }
        let id = Uuid::new_v4().to_string();
        let email = match identity.as_ref() {
            Some(MemberIdentity::Email(email)) => Some(email.clone()),
            _ => None,
        };
        let mobile = match identity.as_ref() {
            Some(MemberIdentity::Mobile(mobile)) => Some(mobile.clone()),
            _ => None,
        };
        let member = Member {
            id: id.clone(),
            tenant_id: tenant_id.clone(),
            email: email.clone(),
            mobile: mobile.clone(),
            nickname: nickname.to_string(),
            avatar: String::new(),
            status: "active".into(),
            last_login_at: None,
            test_only: false,
        };
        self.members.lock().await.insert(id.clone(), member.clone());
        if let Some(email) = email {
            self.by_email
                .lock()
                .await
                .insert((tenant_id.clone(), email), id.clone());
        }
        if let Some(m) = mobile {
            self.by_mobile.lock().await.insert((tenant_id, m), id);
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
        let mut g = self.members.lock().await;
        let Some(member) = g.get_mut(member_id) else {
            return Err("member not found".into());
        };
        let old_identity = match identity {
            MemberIdentity::Email(email) => {
                let old = member.email.replace(email.clone());
                old.map(MemberIdentity::Email)
            }
            MemberIdentity::Mobile(mobile) => {
                let old = member.mobile.replace(mobile.clone());
                old.map(MemberIdentity::Mobile)
            }
        };
        if let Some(old) = old_identity {
            match old {
                MemberIdentity::Email(email) => {
                    self.by_email
                        .lock()
                        .await
                        .remove(&(tenant_id.clone(), email));
                }
                MemberIdentity::Mobile(mobile) => {
                    self.by_mobile
                        .lock()
                        .await
                        .remove(&(tenant_id.clone(), mobile));
                }
            }
        }
        let out = member.clone();
        drop(g);
        match identity {
            MemberIdentity::Email(email) => {
                self.by_email
                    .lock()
                    .await
                    .insert((tenant_id, email.clone()), member_id.to_string());
            }
            MemberIdentity::Mobile(mobile) => {
                self.by_mobile
                    .lock()
                    .await
                    .insert((tenant_id, mobile.clone()), member_id.to_string());
            }
        }
        Ok(out)
    }

    async fn list_page(
        &self,
        start: u64,
        limit: u64,
        q: Option<&str>,
        status: Option<&str>,
        tenant_id: Option<&str>,
    ) -> Result<(Vec<Member>, u64), String> {
        let g = self.members.lock().await;
        let q = q.map(str::trim).filter(|s| !s.is_empty());
        let status = status.map(str::trim).filter(|s| !s.is_empty());
        let tenant_id = tenant_id.map(str::trim).filter(|s| !s.is_empty());
        let filtered: Vec<_> = g
            .values()
            .filter(|member| member_matches_list_filter(member, q, status, tenant_id))
            .cloned()
            .collect();
        let total = filtered.len() as u64;
        let rows = filtered
            .into_iter()
            .skip(start as usize)
            .take(limit as usize)
            .collect();
        Ok((rows, total))
    }

    async fn set_status(&self, member_id: &str, status: &str) -> Result<Member, String> {
        let status = status.trim();
        if !matches!(status, "active" | "disabled") {
            return Err(format!("invalid status `{status}`"));
        }
        let mut g = self.members.lock().await;
        let Some(member) = g.get_mut(member_id) else {
            return Err("member not found".into());
        };
        member.status = status.to_string();
        Ok(member.clone())
    }

    async fn set_test_only(&self, member_id: &str, test_only: bool) -> Result<Member, String> {
        let mut g = self.members.lock().await;
        let Some(member) = g.get_mut(member_id) else {
            return Err("member not found".into());
        };
        member.test_only = test_only;
        Ok(member.clone())
    }

    async fn touch_last_login(&self, member_id: &str) -> Result<(), String> {
        let mut g = self.members.lock().await;
        let Some(member) = g.get_mut(member_id) else {
            return Err("member not found".into());
        };
        member.last_login_at = Some(unix_now().to_string());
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

    async fn revoke_sessions(&self, member_id: &str) -> Result<u64, String> {
        let mut g = self.sessions.lock().await;
        let before = g.len();
        g.retain(|_, (mid, _)| mid != member_id);
        Ok((before - g.len()) as u64)
    }

    async fn revoke_session_token(&self, token: &str) -> Result<bool, String> {
        if !token.starts_with("mbr_") {
            return Ok(false);
        }
        Ok(self
            .sessions
            .lock()
            .await
            .remove(&token_hash(token))
            .is_some())
    }

    async fn update_profile(
        &self,
        member_id: &str,
        nickname: Option<String>,
        avatar: Option<String>,
    ) -> Result<Member, String> {
        let mut g = self.members.lock().await;
        let Some(member) = g.get_mut(member_id) else {
            return Err("member not found".into());
        };
        if let Some(n) = nickname {
            let n = n.trim().to_string();
            if n.is_empty() || n.len() > 64 {
                return Err("invalid nickname".into());
            }
            member.nickname = n;
        }
        if let Some(a) = avatar {
            if a.len() > 512 {
                return Err("invalid avatar".into());
            }
            member.avatar = a;
        }
        Ok(member.clone())
    }
}

pub type SharedMembers = Arc<dyn MemberStore>;

/// Host-provided WeChat code exchange (reads channel vault).
#[async_trait::async_trait]
pub trait WeChatLogin: Send + Sync {
    async fn mnp_login(
        &self,
        application_id: &str,
        code: &str,
    ) -> Result<(String, Option<String>), String>;
    async fn oa_login(
        &self,
        application_id: &str,
        code: &str,
    ) -> Result<(String, Option<String>), String>;
}

#[derive(Clone)]
pub struct WeChatLoginSlot(pub Arc<dyn WeChatLogin>);

pub type SharedWeChatLogin = Arc<dyn WeChatLogin>;
