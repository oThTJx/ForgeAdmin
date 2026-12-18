use async_trait::async_trait;

use super::*;

#[async_trait]
impl MembershipStore for MemoryCommerceStore {
    async fn list_member_levels(&self) -> CommerceResult<Vec<MemberLevel>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<MemberLevel> = state.member_levels.values().cloned().collect();
        rows.sort_by(|a, b| {
            a.min_growth
                .cmp(&b.min_growth)
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(rows)
    }
    async fn upsert_member_level(&self, mut level: MemberLevel) -> CommerceResult<MemberLevel> {
        level.name = level.name.trim().to_string();
        if level.name.is_empty() {
            return Err(CommerceError::Invalid("level name required".into()));
        }
        if !(0..=10_000).contains(&level.discount_bps) {
            return Err(CommerceError::Invalid(
                "discount_bps must be 0..=10000".into(),
            ));
        }
        if !matches!(level.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid level status".into()));
        }
        let now = now_ms();
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        if state.member_levels.values().any(|other| {
            other.id != level.id && other.name == level.name && other.tenant_id == level.tenant_id
        }) {
            return Err(CommerceError::Conflict("level name already exists".into()));
        }
        if level.id.is_empty() {
            level.id = id("lvl");
            level.created_at_unix_ms = now;
        } else if let Some(existing) = state.member_levels.get(&level.id) {
            level.created_at_unix_ms = existing.created_at_unix_ms;
        } else {
            level.created_at_unix_ms = now;
        }
        level.updated_at_unix_ms = now;
        state.member_levels.insert(level.id.clone(), level.clone());
        Ok(level)
    }
    async fn member_account(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<MemberAccountView> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let key = (tenant_id.to_string(), member_id.to_string());
        let growth = state
            .member_accounts
            .entry(key.clone())
            .or_insert_with(|| MemberAccount {
                tenant_id: tenant_id.to_string(),
                member_id: member_id.to_string(),
                level_id: None,
                growth: 0,
                points: 0,
                version: 1,
                updated_at_unix_ms: now_ms(),
            })
            .growth;
        let level = resolve_level(&state.member_levels, tenant_id, growth);
        if let Some(account) = state.member_accounts.get_mut(&key) {
            account.level_id = level.as_ref().map(|level| level.id.clone());
        }
        let account = state
            .member_accounts
            .get(&key)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        Ok(MemberAccountView { account, level })
    }
    async fn list_member_accounts(
        &self,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Vec<MemberAccountView>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<MemberAccountView> = state
            .member_accounts
            .values()
            .filter(|account| {
                tenant_id
                    .map(|tenant| account.tenant_id == tenant)
                    .unwrap_or(true)
            })
            .map(|account| MemberAccountView {
                account: account.clone(),
                level: resolve_level(&state.member_levels, &account.tenant_id, account.growth),
            })
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.account.updated_at_unix_ms));
        Ok(rows)
    }
    async fn member_ledger(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<Vec<MemberLedgerEntry>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<MemberLedgerEntry> = state
            .member_ledger
            .iter()
            .filter(|entry| entry.tenant_id == tenant_id && entry.member_id == member_id)
            .cloned()
            .collect();
        rows.sort_by_key(|entry| std::cmp::Reverse(entry.created_at_unix_ms));
        Ok(rows)
    }
    async fn sign_in(&self, tenant_id: &str, member_id: &str) -> CommerceResult<SigninResult> {
        let now = now_ms();
        let today = day_key(now);
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let key = (tenant_id.to_string(), member_id.to_string(), today);
        if state.signins.contains_key(&key) {
            return Err(CommerceError::Conflict("already signed in today".into()));
        }
        let mut streak = 1i64;
        for offset in 1..=30 {
            let day = day_key(now.saturating_sub(offset * 86_400_000));
            if state
                .signins
                .contains_key(&(tenant_id.to_string(), member_id.to_string(), day))
            {
                streak += 1;
            } else {
                break;
            }
        }
        let points = 5 + streak.min(7);
        state.signins.insert(key, points);
        state.member_ledger.push(MemberLedgerEntry {
            id: id("mlg"),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            kind: "signin".into(),
            growth_delta: 0,
            points_delta: points,
            order_id: None,
            note: Some(format!("streak {streak}")),
            created_at_unix_ms: now,
        });
        let key = (tenant_id.to_string(), member_id.to_string());
        let growth = {
            let account =
                state
                    .member_accounts
                    .entry(key.clone())
                    .or_insert_with(|| MemberAccount {
                        tenant_id: tenant_id.to_string(),
                        member_id: member_id.to_string(),
                        level_id: None,
                        growth: 0,
                        points: 0,
                        version: 1,
                        updated_at_unix_ms: now,
                    });
            account.points += points;
            account.version += 1;
            account.updated_at_unix_ms = now;
            account.growth
        };
        let level = resolve_level(&state.member_levels, tenant_id, growth);
        if let Some(account) = state.member_accounts.get_mut(&key) {
            account.level_id = level.as_ref().map(|level| level.id.clone());
        }
        let account = state
            .member_accounts
            .get(&key)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        Ok(SigninResult {
            points_awarded: points,
            streak,
            account: MemberAccountView { account, level },
        })
    }
}
