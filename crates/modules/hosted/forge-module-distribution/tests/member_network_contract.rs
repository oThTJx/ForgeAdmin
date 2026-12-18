//! Cross-backend contract for `MemberDistributionService` (referral tree,
//! 2-tier accrual, levels, catalog overrides, withdrawals). Memory always runs;
//! Postgres runs when `FORGE_TEST_DATABASE_URL` is set.

use std::sync::Arc;

use forge_module_distribution::{DefaultCommissionHook, MemoryMemberDistribution};
use forge_module_distribution_api::{
    AccrualLine, CatalogRuleFilter, CatalogRuleMode, CatalogSubjectKind, CommissionFilter,
    CommissionKind, CommissionMode, DistributionCatalogRule, DistributionHooks, DistributionLevel,
    DistributionRule, DistributorFilter, MemberDistributionService, OrderRegion, RefundLine,
    RegionAgent, RegionLevel, SettledOrder, WithdrawalFilter,
};

fn ten_percent_rule() -> DistributionRule {
    DistributionRule {
        enabled: true,
        first_bps: 1_000,
        second_bps: 500,
        frozen_days: 0,
        ..DistributionRule::default_for(Some("t1".into()))
    }
}

fn order<'a>(
    order_id: &'a str,
    buyer: &'a str,
    paid_cents: i64,
    lines: &'a [AccrualLine],
) -> SettledOrder<'a> {
    SettledOrder {
        buyer_id: buyer,
        order_id,
        paid_cents,
        lines,
        region: None,
    }
}

fn line(product: &str, sku: &str, quantity: i64, paid: i64) -> AccrualLine {
    AccrualLine {
        product_id: product.into(),
        sku_id: sku.into(),
        quantity,
        line_paid_cents: paid,
    }
}

async fn contract(service: &dyn MemberDistributionService, tag: &str) {
    service
        .install_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)))
        .expect("hooks");
    service
        .upsert_rule(ten_percent_rule())
        .await
        .expect("upsert rule");
    assert_eq!(
        service.rule("t1").await.unwrap().first_bps,
        1_000,
        "{tag}: rule"
    );

    let alice = service
        .ensure_distributor("t1", "alice")
        .await
        .expect("alice");
    let bob = service
        .bind("t1", "bob", &alice.invite_code)
        .await
        .expect("bind bob");
    assert_eq!(
        bob.inviter_id.as_deref(),
        Some("alice"),
        "{tag}: bob inviter"
    );
    let bob = service
        .ensure_distributor("t1", "bob")
        .await
        .expect("bob again");
    let carol = service
        .bind("t1", "carol", &bob.invite_code)
        .await
        .expect("bind carol");
    assert_eq!(
        carol.inviter_id.as_deref(),
        Some("bob"),
        "{tag}: carol inviter"
    );

    let team = service.team("t1", "alice", 3).await.expect("team");
    let members: Vec<&str> = team.iter().map(|row| row.member_id.as_str()).collect();
    assert!(members.contains(&"bob"), "{tag}: bob in team");
    assert!(members.contains(&"carol"), "{tag}: carol in team");

    let admin = service
        .distributors(DistributorFilter {
            tenant_id: Some("t1".into()),
            ..Default::default()
        })
        .await
        .expect("distributors");
    assert_eq!(admin.len(), 3, "{tag}: three distributors");

    let lines = [line("p1", "s1", 1, 10_000)];
    let accrued = service
        .accrue_settled("t1", "mall", &order("order-1", "carol", 10_000, &lines))
        .await
        .expect("accrue");
    assert_eq!(accrued.len(), 2, "{tag}: 2-tier accrual");
    let bob_row = accrued
        .iter()
        .find(|row| row.receiver_id == "bob")
        .expect("bob commission");
    assert_eq!(
        (bob_row.tier, bob_row.amount_cents, bob_row.kind),
        (1, 1_000, CommissionKind::Order),
        "{tag}: tier 1 amount"
    );
    assert_eq!(bob_row.status, "available", "{tag}: unfrozen");
    let alice_row = accrued
        .iter()
        .find(|row| row.receiver_id == "alice")
        .expect("alice commission");
    assert_eq!(
        (alice_row.tier, alice_row.amount_cents),
        (2, 500),
        "{tag}: tier 2 amount"
    );
    assert!(service
        .accrue_settled("t1", "mall", &order("order-1", "carol", 10_000, &lines))
        .await
        .expect("idempotent")
        .is_empty());

    let commissions = service
        .commissions(CommissionFilter {
            tenant_id: Some("t1".into()),
            ..Default::default()
        })
        .await
        .expect("commissions");
    assert_eq!(commissions.len(), 2, "{tag}: commissions listed");
    assert!(
        service
            .ledger("t1", "bob")
            .await
            .expect("ledger")
            .iter()
            .any(|entry| entry.kind == "commission_available" && entry.amount_cents == 1_000),
        "{tag}: ledger credit"
    );

    let withdrawal = service
        .request_withdraw("t1", "bob", 1_000, "bank", "Bob", "6222001")
        .await
        .expect("request withdraw");
    assert_eq!(withdrawal.status, "pending", "{tag}: pending");
    let approved = service
        .decide_withdraw("t1", &withdrawal.id, true, "ops", None)
        .await
        .expect("approve");
    assert_eq!(approved.status, "approved", "{tag}: approved");
    let paid = service
        .mark_withdraw_paid("t1", &withdrawal.id, "ops", "ext-1")
        .await
        .expect("mark paid");
    assert_eq!(paid.status, "paid", "{tag}: paid");
    let listed = service
        .withdrawals(WithdrawalFilter {
            tenant_id: Some("t1".into()),
            member_id: Some("bob".into()),
            ..Default::default()
        })
        .await
        .expect("withdrawals");
    assert!(
        listed
            .iter()
            .any(|row| row.id == paid.id && row.status == "paid"),
        "{tag}: withdrawal listed"
    );
    assert!(
        service
            .decide_withdraw("t2", &withdrawal.id, true, "ops", None)
            .await
            .is_err(),
        "{tag}: withdrawal is tenant scoped"
    );

    let second = service
        .accrue_settled("t1", "mall", &order("order-2", "carol", 10_000, &lines))
        .await
        .expect("accrue second");
    assert_eq!(second.len(), 2, "{tag}: second accrual");
    let reversed = service
        .reverse_order("t1", "mall", "order-2", 10_000, &[])
        .await
        .expect("refund reversal");
    assert_eq!(reversed, 2, "{tag}: both commissions reversed");
    let after = service
        .commissions(CommissionFilter {
            tenant_id: Some("t1".into()),
            ..Default::default()
        })
        .await
        .expect("commissions after refund");
    assert!(
        after
            .iter()
            .filter(|row| row.source_id == "order-2")
            .all(|row| row.status == "cancelled"),
        "{tag}: refunded commissions cancelled"
    );

    catalog_and_line_contract(service, tag).await;
    advanced_contract(service, tag).await;
}

fn level_of(
    tenant: &str,
    rank: i32,
    is_default: bool,
    min_direct_invites: Option<i32>,
) -> DistributionLevel {
    DistributionLevel {
        id: String::new(),
        tenant_id: tenant.into(),
        name: format!("{tenant}-L{rank}"),
        rank,
        enabled: true,
        is_default,
        first_bps: None,
        second_bps: None,
        first_cents: None,
        second_cents: None,
        self_bps: None,
        self_cents: None,
        invite_reward_cents: None,
        min_commission_cents: None,
        min_team_sales_cents: None,
        min_direct_invites,
        min_team_size: None,
        updated_at_unix_ms: 0,
    }
}

async fn advanced_contract(service: &dyn MemberDistributionService, tag: &str) {
    let mut rule = DistributionRule::default_for(Some("t2".into()));
    rule.enabled = true;
    rule.frozen_days = 0;
    rule.min_withdraw_cents = 0;
    rule.self_purchase_enabled = true;
    rule.self_bps = 200;
    rule.invite_reward_cents = 500;
    rule.region_bps = 100;
    service.upsert_rule(rule).await.expect("t2 rule");

    let l1 = service
        .upsert_level(level_of("t2", 1, true, None))
        .await
        .expect("t2 default level");
    let l2 = service
        .upsert_level(level_of("t2", 2, false, Some(1)))
        .await
        .expect("t2 top level");
    let _ = l1;

    let alice = service
        .ensure_distributor("t2", "alice")
        .await
        .expect("t2 alice");
    let bob = service
        .bind("t2", "bob", &alice.invite_code)
        .await
        .expect("t2 bob");
    let bob = service
        .distributor("t2", &bob.member_id)
        .await
        .expect("bob fetch")
        .expect("bob exists");
    let invite_reward = service
        .commissions(CommissionFilter {
            tenant_id: Some("t2".into()),
            receiver_id: Some("alice".into()),
            kind: Some(CommissionKind::Invite),
            ..Default::default()
        })
        .await
        .expect("invite rewards");
    assert_eq!(invite_reward.len(), 1, "{tag}: one invite reward");
    assert_eq!(
        invite_reward[0].amount_cents, 500,
        "{tag}: invite reward amount"
    );
    assert_eq!(
        invite_reward[0].status, "available",
        "{tag}: invite unfrozen"
    );

    let _carol = service
        .bind("t2", "carol", &bob.invite_code)
        .await
        .expect("t2 carol");
    let bob = service
        .distributor("t2", "bob")
        .await
        .expect("bob fetch")
        .expect("bob exists");
    assert_eq!(
        bob.level_id.as_deref(),
        Some(l2.id.as_str()),
        "{tag}: bind upgrades the inviter"
    );

    let lines = [line("p1", "sku-self", 1, 10_000)];
    let rows = service
        .accrue_settled("t2", "mall", &order("o1", "carol", 10_000, &lines))
        .await
        .expect("t2 accrual");
    let self_row = rows
        .iter()
        .find(|row| row.kind == CommissionKind::SelfPurchase)
        .expect("self rebate");
    assert_eq!(
        (self_row.receiver_id.as_str(), self_row.amount_cents),
        ("carol", 200),
        "{tag}: self rebate"
    );
    assert!(
        rows.iter().any(|row| row.kind == CommissionKind::Order
            && row.receiver_id == "bob"
            && row.tier == 1),
        "{tag}: upline commission still accrues"
    );

    service
        .upsert_region_agent(RegionAgent {
            id: String::new(),
            tenant_id: "t2".into(),
            region_level: RegionLevel::Province,
            region_code: "110000".into(),
            member_id: "alice".into(),
            enabled: true,
            mode: None,
            bps: None,
            cents: None,
            updated_at_unix_ms: 0,
        })
        .await
        .expect("region agent");
    let region = OrderRegion {
        province_code: Some("110000".into()),
        city_code: Some("110100".into()),
        district_code: Some("110101".into()),
    };
    let rows = service
        .accrue_settled(
            "t2",
            "mall",
            &SettledOrder {
                buyer_id: "carol",
                order_id: "o2",
                paid_cents: 10_000,
                lines: &lines,
                region: Some(&region),
            },
        )
        .await
        .expect("region accrual");
    let region_row = rows
        .iter()
        .find(|row| row.kind == CommissionKind::Region)
        .expect("region commission");
    assert_eq!(
        (
            region_row.receiver_id.as_str(),
            region_row.amount_cents,
            region_row.region_level.as_deref(),
        ),
        ("alice", 100, Some("province")),
        "{tag}: region commission"
    );

    let guest = service
        .accrue_settled(
            "t2",
            "mall",
            &SettledOrder {
                buyer_id: "guest-buyer",
                order_id: "o3",
                paid_cents: 10_000,
                lines: &lines,
                region: Some(&region),
            },
        )
        .await
        .expect("guest accrual");
    assert_eq!(
        guest
            .iter()
            .filter(|row| row.kind == CommissionKind::Region)
            .count(),
        1,
        "{tag}: region pays for non-distributor buyers"
    );

    let reversed = service
        .reverse_order(
            "t2",
            "mall",
            "o2",
            5_000,
            &[RefundLine {
                product_id: "p1".into(),
                sku_id: "sku-self".into(),
                refund_cents: 5_000,
            }],
        )
        .await
        .expect("region refund");
    assert!(reversed >= 3, "{tag}: region+order+self reversed");
    let regions = service
        .commissions(CommissionFilter {
            tenant_id: Some("t2".into()),
            kind: Some(CommissionKind::Region),
            source_id_prefix: Some("o2".into()),
            ..Default::default()
        })
        .await
        .expect("region rows");
    assert_eq!(regions.len(), 1, "{tag}: region row listed");
    assert_eq!(
        regions[0].reversed_cents, 50,
        "{tag}: region refund is proportional"
    );

    service
        .set_member_level("t2", "bob", Some(&l1.id))
        .await
        .expect("lock bob");
    service
        .bind("t2", "erin", &bob.invite_code)
        .await
        .expect("t2 erin");
    let bob = service
        .distributor("t2", "bob")
        .await
        .expect("bob fetch")
        .expect("bob exists");
    assert_eq!(
        bob.level_id.as_deref(),
        Some(l1.id.as_str()),
        "{tag}: manual lock blocks grading"
    );
    service
        .clear_manual_level("t2", "bob")
        .await
        .expect("unlock bob");
    let bob = service
        .evaluate_member("t2", "bob")
        .await
        .expect("reevaluate bob");
    assert_eq!(
        bob.level_id.as_deref(),
        Some(l2.id.as_str()),
        "{tag}: reevaluation after unlock"
    );
}

fn level(rank: i32, is_default: bool, first_bps: i32, second_bps: i32) -> DistributionLevel {
    DistributionLevel {
        id: String::new(),
        tenant_id: "t1".into(),
        name: format!("L{rank}"),
        rank,
        enabled: true,
        is_default,
        first_bps: Some(first_bps),
        second_bps: Some(second_bps),
        first_cents: None,
        second_cents: None,
        self_bps: None,
        self_cents: None,
        invite_reward_cents: None,
        min_commission_cents: None,
        min_team_sales_cents: None,
        min_direct_invites: if is_default { None } else { Some(0) },
        min_team_size: None,
        updated_at_unix_ms: 0,
    }
}

async fn catalog_and_line_contract(service: &dyn MemberDistributionService, tag: &str) {
    let default_level = service
        .upsert_level(level(1, true, 1_000, 500))
        .await
        .expect("default level");
    let top_level = service
        .upsert_level(level(2, false, 2_000, 800))
        .await
        .expect("top level");
    let listed = service.list_levels("t1").await.expect("list levels");
    assert_eq!(listed.len(), 2, "{tag}: levels listed");

    let bob = service
        .set_member_level("t1", "bob", Some(&top_level.id))
        .await
        .expect("set bob");
    assert_eq!(
        bob.level_id.as_deref(),
        Some(top_level.id.as_str()),
        "{tag}: bob level"
    );
    assert!(bob.level_manual, "{tag}: manual lock");
    service
        .set_member_level("t1", "alice", Some(&top_level.id))
        .await
        .expect("set alice");

    let sku_rule = DistributionCatalogRule {
        id: String::new(),
        tenant_id: "t1".into(),
        source_module: "mall".into(),
        subject_kind: CatalogSubjectKind::Sku,
        subject_id: "sku-a".into(),
        level_id: Some(top_level.id.clone()),
        enabled: true,
        mode: CatalogRuleMode::Percent,
        first_bps: Some(3_000),
        second_bps: Some(1_200),
        first_cents: None,
        second_cents: None,
        updated_at_unix_ms: 0,
    };
    service
        .upsert_catalog_rule(sku_rule)
        .await
        .expect("sku rule");
    let listed = service
        .list_catalog_rules(CatalogRuleFilter {
            tenant_id: Some("t1".into()),
            ..Default::default()
        })
        .await
        .expect("catalog");
    assert_eq!(listed.len(), 1, "{tag}: catalog listed");
    assert_eq!(listed[0].level_id.as_deref(), Some(top_level.id.as_str()));

    let lines = [line("p1", "sku-a", 1, 10_000)];
    let accrued = service
        .accrue_settled("t1", "mall", &order("order-3", "carol", 10_000, &lines))
        .await
        .expect("line accrual");
    assert_eq!(accrued.len(), 2, "{tag}: line accrual tiers");
    let bob_line = accrued
        .iter()
        .find(|row| row.receiver_id == "bob")
        .expect("bob line");
    assert_eq!(
        (
            bob_line.tier,
            bob_line.amount_cents,
            bob_line.source_id.as_str(),
            bob_line.product_id.as_deref(),
            bob_line.sku_id.as_deref(),
            bob_line.commission_mode,
        ),
        (
            1,
            3_000,
            "order-3#sku-a",
            Some("p1"),
            Some("sku-a"),
            Some(CommissionMode::Percent)
        ),
        "{tag}: sku override by level"
    );
    let alice_line = accrued
        .iter()
        .find(|row| row.receiver_id == "alice")
        .expect("alice line");
    assert_eq!((alice_line.tier, alice_line.amount_cents), (2, 1_200));

    service
        .upsert_catalog_rule(DistributionCatalogRule {
            id: String::new(),
            tenant_id: "t1".into(),
            source_module: "mall".into(),
            subject_kind: CatalogSubjectKind::Sku,
            subject_id: "sku-off".into(),
            level_id: None,
            enabled: false,
            mode: CatalogRuleMode::Inherit,
            first_bps: None,
            second_bps: None,
            first_cents: None,
            second_cents: None,
            updated_at_unix_ms: 0,
        })
        .await
        .expect("disabled sku");
    let skipped = service
        .accrue_settled(
            "t1",
            "mall",
            &order(
                "order-4",
                "carol",
                10_000,
                &[line("p1", "sku-off", 1, 10_000)],
            ),
        )
        .await
        .expect("disabled accrual");
    assert!(skipped.is_empty(), "{tag}: disabled sku skips");

    service
        .upsert_catalog_rule(DistributionCatalogRule {
            id: String::new(),
            tenant_id: "t1".into(),
            source_module: "mall".into(),
            subject_kind: CatalogSubjectKind::Sku,
            subject_id: "sku-fixed".into(),
            level_id: Some(top_level.id.clone()),
            enabled: true,
            mode: CatalogRuleMode::Fixed,
            first_bps: None,
            second_bps: None,
            first_cents: Some(250),
            second_cents: Some(100),
            updated_at_unix_ms: 0,
        })
        .await
        .expect("fixed sku");
    let fixed = service
        .accrue_settled(
            "t1",
            "mall",
            &order(
                "order-5",
                "carol",
                10_000,
                &[line("p1", "sku-fixed", 2, 10_000)],
            ),
        )
        .await
        .expect("fixed accrual");
    let bob_fixed = fixed
        .iter()
        .find(|row| row.receiver_id == "bob")
        .expect("bob fixed");
    assert_eq!(
        (bob_fixed.amount_cents, bob_fixed.commission_mode),
        (500, Some(CommissionMode::Fixed)),
        "{tag}: fixed amount per item"
    );
    let alice_fixed = fixed
        .iter()
        .find(|row| row.receiver_id == "alice")
        .expect("alice fixed");
    assert_eq!(alice_fixed.amount_cents, 200, "{tag}: fixed tier 2");

    let reversed = service
        .reverse_order(
            "t1",
            "mall",
            "order-3",
            5_000,
            &[RefundLine {
                product_id: "p1".into(),
                sku_id: "sku-a".into(),
                refund_cents: 5_000,
            }],
        )
        .await
        .expect("partial line refund");
    assert_eq!(reversed, 2, "{tag}: refunded matching lines");
    let partial = service
        .commissions(CommissionFilter {
            tenant_id: Some("t1".into()),
            source_module: Some("mall".into()),
            source_id_prefix: Some("order-3#".into()),
            ..Default::default()
        })
        .await
        .expect("partial commissions");
    assert!(
        partial
            .iter()
            .all(|row| row.reversed_cents == row.amount_cents / 2),
        "{tag}: line refund is proportional"
    );

    let reversed = service
        .reverse_order("t1", "mall", "order-5", 10_000, &[])
        .await
        .expect("fallback refund");
    assert_eq!(reversed, 2, "{tag}: fallback reverses rows");
    let fallback = service
        .commissions(CommissionFilter {
            tenant_id: Some("t1".into()),
            source_module: Some("mall".into()),
            source_id_prefix: Some("order-5#".into()),
            ..Default::default()
        })
        .await
        .expect("fallback commissions");
    assert_eq!(fallback.len(), 2, "{tag}: fallback rows listed");
    assert!(
        fallback.iter().all(|row| row.status == "cancelled"),
        "{tag}: full fallback refund cancels"
    );

    service
        .delete_catalog_rule(
            "t1",
            "mall",
            CatalogSubjectKind::Sku,
            "sku-a",
            Some(top_level.id.as_str()),
        )
        .await
        .expect("delete catalog");
    assert!(service
        .catalog_rule(
            "t1",
            "mall",
            CatalogSubjectKind::Sku,
            "sku-a",
            Some(top_level.id.as_str())
        )
        .await
        .expect("catalog after delete")
        .is_none());

    let released = service
        .clear_manual_level("t1", "bob")
        .await
        .expect("clear lock");
    assert!(!released.level_manual, "{tag}: manual lock cleared");
    let _ = default_level;
}

#[tokio::test]
async fn member_distribution_contract() {
    let memory = MemoryMemberDistribution::new();
    contract(&memory, "memory").await;

    #[cfg(feature = "postgres")]
    if let Some(url) = test_pg_url() {
        let admin = sqlx::PgPool::connect(&url)
            .await
            .expect("connect FORGE_TEST_DATABASE_URL");
        sqlx::raw_sql(sqlx::AssertSqlSafe(include_str!(
            "../src/migrations/0001_baseline.sql"
        )))
        .execute(&admin)
        .await
        .expect("schema");
        sqlx::raw_sql(
            "TRUNCATE distribution_withdrawal, distribution_ledger, distribution_commission, \
             distribution_catalog_rule, distribution_account, distribution_member, \
             distribution_level, distribution_rule CASCADE",
        )
        .execute(&admin)
        .await
        .expect("truncate distribution");
        let db = forge_data_postgres::PgDatabase::connect(&url)
            .await
            .expect("connect FORGE_TEST_DATABASE_URL");
        let service = forge_module_distribution::PgMemberDistribution::new(db);
        contract(&service, "postgres").await;
    }
}

#[cfg(feature = "postgres")]
fn test_pg_url() -> Option<String> {
    match std::env::var("FORGE_TEST_DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => Some(url),
        _ => {
            assert!(
                std::env::var("FORGE_REQUIRE_PG_TESTS").is_err(),
                "FORGE_REQUIRE_PG_TESTS=1 but FORGE_TEST_DATABASE_URL is unset"
            );
            None
        }
    }
}
