use super::*;

#[async_trait::async_trait]
impl MemberAdmin for MemoryMemberStore {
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

    async fn list_by_ids(
        &self,
        ids: &[String],
        tenant_id: Option<&str>,
    ) -> Result<Vec<Member>, String> {
        let tenant_id = tenant_id.map(str::trim).filter(|s| !s.is_empty());
        let g = self.members.lock().await;
        Ok(ids
            .iter()
            .filter_map(|id| g.get(id))
            .filter(|member| tenant_id.is_none_or(|tenant| member.tenant_id == tenant))
            .cloned()
            .collect())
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
}
