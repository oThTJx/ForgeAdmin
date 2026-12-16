use super::*;

#[async_trait::async_trait]
impl MemberWrites for MemoryMemberStore {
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
