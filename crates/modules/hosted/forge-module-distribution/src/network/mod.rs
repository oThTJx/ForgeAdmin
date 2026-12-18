//! Member distribution network (3-level tree, 2-tier commission).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_module_distribution_api::{
    ApiError, CommissionFilter, CommissionRecord, DistributionAccount, DistributionCatalogRule,
    DistributionHooks, DistributionLedgerEntry, DistributionLevel, DistributionOverview,
    DistributionRule, Distributor, DistributorAdminView, DistributorFilter,
    MemberDistributionService, Withdrawal, WithdrawalFilter,
};
use uuid::Uuid;

use forge_module_distribution_api::{
    CommissionAccrual, CommissionLedger, DistributionRules, DistributorService, ReferralNetwork,
    WithdrawalService,
};

mod memory_accrual;
mod memory_catalog;
mod memory_distributors;
mod memory_ledger;
mod memory_levels;
mod memory_network;
mod memory_regions;
mod memory_rules;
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
struct DistributionState {
    rules: Mutex<BTreeMap<Option<String>, DistributionRule>>,
    members: Mutex<BTreeMap<(String, String), Distributor>>,
    accounts: Mutex<BTreeMap<(String, String), DistributionAccount>>,
    commissions: Mutex<Vec<CommissionRecord>>,
    catalog: Mutex<Vec<DistributionCatalogRule>>,
    levels: Mutex<Vec<DistributionLevel>>,
    region_agents: Mutex<Vec<forge_module_distribution_api::RegionAgent>>,
    ledger: Mutex<Vec<DistributionLedgerEntry>>,
    withdrawals: Mutex<BTreeMap<String, Withdrawal>>,
}

pub struct MemoryMemberDistribution {
    states: Mutex<BTreeMap<String, Arc<DistributionState>>>,
    hooks: Mutex<DistributionHooks>,
}

impl Default for MemoryMemberDistribution {
    fn default() -> Self {
        Self {
            states: Mutex::new(BTreeMap::new()),
            hooks: Mutex::new(DistributionHooks::default()),
        }
    }
}

impl MemoryMemberDistribution {
    pub fn new() -> Self {
        Self::default()
    }

    /// Per-TenantProduct state partition. Context-free legacy callers (unit
    /// tests/scaffolding) share the unscoped partition; product-scoped requests
    /// never see another instance's rows.
    fn scoped(&self) -> Arc<DistributionState> {
        let key = forge_kernel::core::current_tenant_product_id()
            .unwrap_or_else(|| "__unscoped__".to_string());
        let mut states = self.states.lock().expect("distribution scopes");
        states
            .entry(key)
            .or_insert_with(|| Arc::new(DistributionState::default()))
            .clone()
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
    use forge_module_distribution_api::{
        AccrualLine, CommissionFilter, DistributionRule, SettledOrder, WithdrawalFilter,
    };

    async fn enabled_store() -> MemoryMemberDistribution {
        let store = MemoryMemberDistribution::new();
        store
            .upsert_rule(DistributionRule {
                enabled: true,
                min_withdraw_cents: 0,
                ..DistributionRule::default_for(Some("t1".into()))
            })
            .await
            .unwrap();
        store
    }

    fn order<'a>(order_id: &'a str, buyer: &'a str, lines: &'a [AccrualLine]) -> SettledOrder<'a> {
        SettledOrder {
            buyer_id: buyer,
            order_id,
            paid_cents: 10_000,
            lines,
            region: None,
        }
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

        let lines = [AccrualLine {
            product_id: "p1".into(),
            sku_id: "s1".into(),
            quantity: 1,
            line_paid_cents: 10_000,
        }];
        let commissions = store
            .accrue_settled("t1", "mall", &order("ord-1", "C", &lines))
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
        assert!(store
            .accrue_settled("t1", "mall", &order("ord-1", "C", &lines))
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn contribution_hook_applies_per_tier() {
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
        let lines = [AccrualLine {
            product_id: "p1".into(),
            sku_id: "s1".into(),
            quantity: 1,
            line_paid_cents: 10_000,
        }];
        let commissions = store
            .accrue_settled("t1", "mall", &order("ord-hook", "C", &lines))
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
        assert_eq!(second.bps, 1200);
    }

    #[tokio::test]
    async fn hooks_do_not_scale_fixed_amounts() {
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

        let store = MemoryMemberDistribution::new();
        let mut rule = DistributionRule::default_for(Some("t1".into()));
        rule.enabled = true;
        rule.commission_mode = forge_module_distribution_api::CommissionMode::Fixed;
        rule.first_cents = 300;
        rule.second_cents = 100;
        store.upsert_rule(rule).await.unwrap();
        store
            .install_hooks(DistributionHooks {
                items: vec![Arc::new(FlatTwelvePercent)],
            })
            .unwrap();
        let a = store.ensure_distributor("t1", "A").await.unwrap();
        let b = store.bind("t1", "B", &a.invite_code).await.unwrap();
        store.bind("t1", "C", &b.invite_code).await.unwrap();
        let lines = [AccrualLine {
            product_id: "p1".into(),
            sku_id: "s1".into(),
            quantity: 2,
            line_paid_cents: 10_000,
        }];
        let rows = store
            .accrue_settled("t1", "mall", &order("ord-fixed", "C", &lines))
            .await
            .unwrap();
        let first = rows.iter().find(|row| row.receiver_id == "B").unwrap();
        let second = rows.iter().find(|row| row.receiver_id == "A").unwrap();
        assert_eq!(first.amount_cents, 600);
        assert_eq!(second.amount_cents, 200);
        assert_eq!(first.bps, 0);
    }

    #[tokio::test]
    async fn release_refund_and_withdraw_flow() {
        let store = enabled_store().await;
        let a = store.ensure_distributor("t1", "A").await.unwrap();
        let _b = store.bind("t1", "B", &a.invite_code).await.unwrap();
        let lines = [AccrualLine {
            product_id: "p1".into(),
            sku_id: "s1".into(),
            quantity: 1,
            line_paid_cents: 10_000,
        }];
        store
            .accrue_settled("t1", "mall", &order("ord-2", "B", &lines))
            .await
            .unwrap();
        assert_eq!(store.release_due(u64::MAX).await.unwrap(), 1);
        let account = store.overview("t1", "A").await.unwrap().account;
        assert_eq!(account.available_cents, 1000);
        assert_eq!(account.frozen_cents, 0);

        assert_eq!(
            store
                .reverse_order("t1", "mall", "ord-2", 5_000, &[])
                .await
                .unwrap(),
            1
        );
        let account = store.overview("t1", "A").await.unwrap().account;
        assert_eq!(account.available_cents, 500);
        let records = store
            .commissions(CommissionFilter {
                tenant_id: Some("t1".into()),
                receiver_id: Some("A".into()),
                status: None,
                kind: None,
                source_module: None,
                source_id_prefix: None,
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
            .decide_withdraw("t1", &withdrawal.id, true, "ops", None)
            .await
            .unwrap();
        assert_eq!(approved.status, "approved");
        let paid = store
            .mark_withdraw_paid("t1", &withdrawal.id, "ops", "tx-1")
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

    #[tokio::test]
    async fn refund_fallback_allocates_across_rows() {
        let store = enabled_store().await;
        let a = store.ensure_distributor("t1", "A").await.unwrap();
        let _b = store.bind("t1", "B", &a.invite_code).await.unwrap();
        let lines = [
            AccrualLine {
                product_id: "p1".into(),
                sku_id: "s1".into(),
                quantity: 1,
                line_paid_cents: 10_000,
            },
            AccrualLine {
                product_id: "p2".into(),
                sku_id: "s2".into(),
                quantity: 1,
                line_paid_cents: 10_000,
            },
        ];
        let order = SettledOrder {
            buyer_id: "B",
            order_id: "ord-3",
            paid_cents: 20_000,
            lines: &lines,
            region: None,
        };
        store.accrue_settled("t1", "mall", &order).await.unwrap();
        let reversed = store
            .reverse_order("t1", "mall", "ord-3", 10_000, &[])
            .await
            .unwrap();
        assert_eq!(reversed, 2);
        let rows = store
            .commissions(CommissionFilter {
                tenant_id: Some("t1".into()),
                source_module: Some("mall".into()),
                source_id_prefix: Some("ord-3#".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(rows.iter().all(|row| row.reversed_cents == 500));
    }
}
