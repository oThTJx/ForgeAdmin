use super::*;

#[async_trait::async_trait]
impl MemberLookup for MemoryMemberStore {
    async fn get(&self, id: &str) -> Result<Option<Member>, String> {
        Ok(self.members.lock().await.get(id).cloned())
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
}
