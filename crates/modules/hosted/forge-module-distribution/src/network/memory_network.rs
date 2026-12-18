use super::*;

#[async_trait]
impl ReferralNetwork for MemoryMemberDistribution {
    async fn team(
        &self,
        tenant_id: &str,
        member_id: &str,
        depth: i32,
    ) -> Result<Vec<Distributor>, ApiError> {
        let scoped = self.scoped();
        let depth = depth.clamp(1, 3);
        let members = scoped.members.lock().expect("members");
        let mut current = vec![member_id.to_string()];
        let mut out = Vec::new();
        for _ in 0..depth {
            let mut next = Vec::new();
            for parent in &current {
                for row in members.values().filter(|row| {
                    row.tenant_id == tenant_id && row.inviter_id.as_deref() == Some(parent.as_str())
                }) {
                    out.push(row.clone());
                    next.push(row.member_id.clone());
                }
            }
            if next.is_empty() {
                break;
            }
            current = next;
        }
        Ok(out)
    }

    async fn distributors(
        &self,
        filter: DistributorFilter,
    ) -> Result<Vec<DistributorAdminView>, ApiError> {
        let scoped = self.scoped();
        let members = scoped.members.lock().expect("members");
        let mut accounts = scoped.accounts.lock().expect("accounts");
        let needle = filter.query.as_ref().map(|q| q.to_lowercase());
        let member_ids: std::collections::HashSet<&str> =
            filter.member_ids.iter().map(String::as_str).collect();
        let mut rows: Vec<DistributorAdminView> = members
            .values()
            .filter(|row| {
                filter
                    .tenant_id
                    .as_deref()
                    .map(|tenant| row.tenant_id == tenant)
                    .unwrap_or(true)
            })
            .filter(|row| {
                filter
                    .status
                    .as_deref()
                    .map(|status| row.status == status)
                    .unwrap_or(true)
            })
            .filter(|row| {
                needle.as_ref().is_none_or(|query| {
                    row.member_id.to_lowercase().contains(query)
                        || row.invite_code.to_lowercase().contains(query)
                        || member_ids.contains(row.member_id.as_str())
                })
            })
            .map(|row| DistributorAdminView {
                distributor: row.clone(),
                account: account_for(&mut accounts, &row.tenant_id, &row.member_id).clone(),
            })
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.distributor.joined_at_unix_ms));
        let offset = filter.offset.unwrap_or(0).max(0) as usize;
        let limit = filter.limit.unwrap_or(50).max(1) as usize;
        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }
}
