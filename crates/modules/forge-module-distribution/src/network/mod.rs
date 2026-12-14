//! Member distribution network (3-level tree, 2-tier commission).

use std::collections::BTreeMap;
use std::sync::Mutex;

use async_trait::async_trait;
use forge_module_distribution_api::{
    ApiError, CommissionFilter, CommissionRecord, DistributionAccount, DistributionHooks,
    DistributionLedgerEntry, DistributionOverview, DistributionRule, Distributor,
    DistributorAdminView, DistributorFilter, MemberDistributionService, Withdrawal,
    WithdrawalFilter,
};
use uuid::Uuid;

use forge_module_distribution_api::{CommissionAccrual, CommissionLedger, DistributionRules, DistributorService, ReferralNetwork, WithdrawalService};

mod memory_rules;
mod memory_distributors;
mod memory_network;
mod memory_accrual;
mod memory_ledger;
mod memory_withdrawals;

impl MemberDistributionService for MemoryMemberDistribution {}


fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn id(prefix: &str) -> String {
    format!("{prefix}_{}", Uuid::new_v4().simple())
}

fn rule_for(rules: &BTreeMap<Option<String>, DistributionRule>, tenant: &str) -> DistributionRule {
    rules
        .get(&Some(tenant.to_string()))
        .or_else(|| rules.get(&None))
        .cloned()
        .unwrap_or_else(|| DistributionRule::default_for(Some(tenant.to_string())))
}

fn account_for<'a>(
    accounts: &'a mut BTreeMap<(String, String), DistributionAccount>,
    tenant: &str,
    member: &str,
) -> &'a mut DistributionAccount {
    accounts
        .entry((tenant.to_string(), member.to_string()))
        .or_insert_with(|| DistributionAccount {
            tenant_id: tenant.to_string(),
            member_id: member.to_string(),
            frozen_cents: 0,
            available_cents: 0,
            withdrawn_cents: 0,
            version: 1,
            updated_at_unix_ms: now_ms(),
        })
}

#[derive(Default)]
pub struct MemoryMemberDistribution {
    rules: Mutex<BTreeMap<Option<String>, DistributionRule>>,
    members: Mutex<BTreeMap<(String, String), Distributor>>,
    accounts: Mutex<BTreeMap<(String, String), DistributionAccount>>,
    commissions: Mutex<Vec<CommissionRecord>>,
    ledger: Mutex<Vec<DistributionLedgerEntry>>,
    withdrawals: Mutex<BTreeMap<String, Withdrawal>>,
    hooks: Mutex<DistributionHooks>,
}

impl MemoryMemberDistribution {
    pub fn new() -> Self {
        Self::default()
    }

    fn effective_bps(&self, total_cents: i64, base_bps: i32) -> i32 {
        let hooks = self.hooks.lock().expect("hooks");
        let mut items: Vec<_> = hooks.iter().collect();
        items.sort_by(|a, b| {
            a.priority()
                .cmp(&b.priority())
                .then_with(|| a.code().cmp(b.code()))
        });
        let mut bps = base_bps.max(0) as u32;
        for hook in items {
            bps = hook.commission_bps(total_cents, bps);
        }
        bps as i32
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use forge_module_distribution_api::{CommissionFilter, DistributionRule, WithdrawalFilter};

    async fn enabled_store() -> MemoryMemberDistribution {
        let store = MemoryMemberDistribution::new();
        store
            .upsert_rule(DistributionRule {
                tenant_id: Some("t1".into()),
                enabled: true,
                first_bps: 1000,
                second_bps: 500,
                max_depth: 3,
                frozen_days: 7,
                min_withdraw_cents: 0,
                withdraw_fee_bps: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        store
    }

    #[tokio::test]
    async fn three_level_tree_and_two_tier_commission() {
        let store = enabled_store().await;
        let a = store.ensure_distributor("t1", "A").await.unwrap();
        let b = store.bind("t1", "B", &a.invite_code).await.unwrap();
        let c = store.bind("t1", "C", &b.invite_code).await.unwrap();
        assert_eq!(c.depth, 3);
        assert!(store.bind("t1", "D", &c.invite_code).await.is_err());
        assert!(store.bind("t1", "A", &c.invite_code).await.is_err());

        let commissions = store
            .on_paid("t1", "C", "mall", "ord-1", 10_000)
            .await
            .unwrap();
        assert_eq!(commissions.len(), 2);
        let b_commission = commissions
            .iter()
            .find(|row| row.receiver_id == "B")
            .unwrap();
        let a_commission = commissions
            .iter()
            .find(|row| row.receiver_id == "A")
            .unwrap();
        assert_eq!((b_commission.tier, b_commission.amount_cents), (1, 1000));
        assert_eq!((a_commission.tier, a_commission.amount_cents), (2, 500));
        assert_eq!(
            store
                .overview("t1", "B")
                .await
                .unwrap()
                .account
                .frozen_cents,
            1000
        );
        assert_eq!(
            store
                .on_paid("t1", "C", "mall", "ord-1", 10_000)
                .await
                .unwrap()
                .len(),
            0
        );
    }

    #[tokio::test]
    async fn contribution_hook_scales_both_commission_tiers() {
        use forge_module_distribution_api::DistributionHook;
        use std::sync::Arc;

        struct FlatTwelvePercent;
        impl DistributionHook for FlatTwelvePercent {
            fn code(&self) -> &'static str {
                "flat-1200"
            }
            fn commission_bps(&self, _total_cents: i64, _base_bps: u32) -> u32 {
                1200
            }
        }

        let store = enabled_store().await;
        store
            .install_hooks(DistributionHooks {
                items: vec![Arc::new(FlatTwelvePercent)],
            })
            .unwrap();
        let a = store.ensure_distributor("t1", "A").await.unwrap();
        let b = store.bind("t1", "B", &a.invite_code).await.unwrap();
        store.bind("t1", "C", &b.invite_code).await.unwrap();
        let commissions = store
            .on_paid("t1", "C", "mall", "ord-hook", 10_000)
            .await
            .unwrap();
        let first = commissions
            .iter()
            .find(|row| row.receiver_id == "B")
            .unwrap();
        let second = commissions
            .iter()
            .find(|row| row.receiver_id == "A")
            .unwrap();
        assert_eq!(first.bps, 1200);
        assert_eq!(second.bps, 600);
    }

    #[tokio::test]
    async fn release_refund_and_withdraw_flow() {
        let store = enabled_store().await;
        let a = store.ensure_distributor("t1", "A").await.unwrap();
        let _b = store.bind("t1", "B", &a.invite_code).await.unwrap();
        store
            .on_paid("t1", "B", "mall", "ord-2", 10_000)
            .await
            .unwrap();
        assert_eq!(store.release_due(u64::MAX).await.unwrap(), 1);
        let account = store.overview("t1", "A").await.unwrap().account;
        assert_eq!(account.available_cents, 1000);
        assert_eq!(account.frozen_cents, 0);

        assert_eq!(
            store.on_refund("t1", "mall", "ord-2", 5_000).await.unwrap(),
            1
        );
        let account = store.overview("t1", "A").await.unwrap().account;
        assert_eq!(account.available_cents, 500);
        let records = store
            .commissions(CommissionFilter {
                tenant_id: Some("t1".into()),
                receiver_id: Some("A".into()),
                status: None,
                limit: None,
                offset: None,
            })
            .await
            .unwrap();
        assert_eq!(records[0].reversed_cents, 500);

        let withdrawal = store
            .request_withdraw("t1", "A", 500, "bank", "A", "6222")
            .await
            .unwrap();
        assert_eq!(withdrawal.net_cents, 500);
        let approved = store
            .decide_withdraw(&withdrawal.id, true, "ops", None)
            .await
            .unwrap();
        assert_eq!(approved.status, "approved");
        let paid = store
            .mark_withdraw_paid(&withdrawal.id, "ops", "tx-1")
            .await
            .unwrap();
        assert_eq!(paid.status, "paid");
        let account = store.overview("t1", "A").await.unwrap().account;
        assert_eq!(account.available_cents, 0);
        assert_eq!(account.withdrawn_cents, 500);
        let withdrawals = store
            .withdrawals(WithdrawalFilter {
                tenant_id: Some("t1".into()),
                member_id: Some("A".into()),
                status: None,
                limit: None,
                offset: None,
            })
            .await
            .unwrap();
        assert_eq!(withdrawals.len(), 1);
    }
}
