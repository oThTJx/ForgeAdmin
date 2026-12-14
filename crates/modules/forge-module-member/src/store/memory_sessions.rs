use super::*;

#[async_trait::async_trait]
impl MemberSessions for MemoryMemberStore {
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
}
