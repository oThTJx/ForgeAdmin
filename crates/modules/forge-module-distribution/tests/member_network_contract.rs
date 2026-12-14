//! Cross-backend contract for `MemberDistributionService` (referral tree,
//! 2-tier accrual, withdrawal lifecycle). Memory always runs; Postgres runs when
//! `FORGE_TEST_DATABASE_URL` is set.

use std::sync::Arc;

use forge_module_distribution::{DefaultCommissionHook, MemoryMemberDistribution};
use forge_module_distribution_api::{
    CommissionFilter, DistributionHooks, DistributionRule, DistributorFilter,
    MemberDistributionService, WithdrawalFilter,
};

fn rule() -> DistributionRule {
    DistributionRule {
        tenant_id: Some("t1".into()),
        enabled: true,
        first_bps: 1_000,
        second_bps: 500,
        max_depth: 3,
        frozen_days: 0,
        min_withdraw_cents: 0,
        withdraw_fee_bps: 0,
        updated_at_unix_ms: 0,
    }
}

async fn contract(service: &dyn MemberDistributionService, tag: &str) {
    service
        .install_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)))
        .expect("hooks");
    service.upsert_rule(rule()).await.expect("upsert rule");
    assert_eq!(service.rule("t1").await.unwrap().first_bps, 1_000, "{tag}: rule");

    let alice = service.ensure_distributor("t1", "alice").await.expect("alice");
    let bob = service
        .bind("t1", "bob", &alice.invite_code)
        .await
        .expect("bind bob");
    assert_eq!(bob.inviter_id.as_deref(), Some("alice"), "{tag}: bob inviter");
    let bob = service.ensure_distributor("t1", "bob").await.expect("bob again");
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

    let accrued = service
        .on_paid("t1", "carol", "mall", "order-1", 10_000)
        .await
        .expect("accrue");
    assert_eq!(accrued.len(), 2, "{tag}: 2-tier accrual");
    let bob_row = accrued
        .iter()
        .find(|row| row.receiver_id == "bob")
        .expect("bob commission");
    assert_eq!(
        (bob_row.tier, bob_row.amount_cents),
        (1, 1_000),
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
        .decide_withdraw(&withdrawal.id, true, "ops", None)
        .await
        .expect("approve");
    assert_eq!(approved.status, "approved", "{tag}: approved");
    let paid = service
        .mark_withdraw_paid(&withdrawal.id, "ops", "ext-1")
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
        listed.iter().any(|row| row.id == paid.id && row.status == "paid"),
        "{tag}: withdrawal listed"
    );

    let second = service
        .on_paid("t1", "carol", "mall", "order-2", 10_000)
        .await
        .expect("accrue second");
    assert_eq!(second.len(), 2, "{tag}: second accrual");
    let reversed = service
        .on_refund("t1", "mall", "order-2", 10_000)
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
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            forge_module_distribution::DISTRIBUTION_ACCRUAL_SCHEMA_SQL,
        ))
        .execute(&admin)
        .await
        .expect("schema");
        sqlx::raw_sql(
            "TRUNCATE distribution_withdrawal, distribution_ledger, distribution_commission, \
             distribution_account, distribution_member, distribution_rule, distribution_accrual \
             CASCADE",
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
