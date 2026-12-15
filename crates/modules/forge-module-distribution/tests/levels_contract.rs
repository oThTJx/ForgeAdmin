use forge_module_distribution::MemoryMemberDistribution;
use forge_module_distribution_api::{
    DistributionLevel, DistributionRule, DistributionRules, DistributorService, LevelRules,
};

fn rule() -> DistributionRule {
    DistributionRule {
        enabled: true,
        ..DistributionRule::default_for(Some("t1".into()))
    }
}

fn level(id: &str, rank: i32, default: bool) -> DistributionLevel {
    DistributionLevel {
        id: id.into(),
        tenant_id: "t1".into(),
        name: format!("L{rank}"),
        rank,
        enabled: true,
        is_default: default,
        first_bps: Some(1000),
        second_bps: Some(500),
        first_cents: None,
        second_cents: None,
        self_bps: None,
        self_cents: None,
        invite_reward_cents: None,
        min_commission_cents: None,
        min_team_sales_cents: None,
        min_direct_invites: if default { None } else { Some(0) },
        min_team_size: None,
        updated_at_unix_ms: 0,
    }
}

#[tokio::test]
async fn level_crud_and_manual_assignment() {
    let service = MemoryMemberDistribution::new();
    service.upsert_rule(rule()).await.unwrap();
    service.ensure_distributor("t1", "a").await.unwrap();
    let default = service.upsert_level(level("l1", 1, true)).await.unwrap();
    service.upsert_level(level("l2", 2, false)).await.unwrap();
    assert_eq!(service.list_levels("t1").await.unwrap().len(), 2);

    let distributor = service
        .set_member_level("t1", "a", Some("l2"))
        .await
        .unwrap();
    assert_eq!(distributor.level_id.as_deref(), Some("l2"));
    assert!(distributor.level_manual);

    let distributor = service.clear_manual_level("t1", "a").await.unwrap();
    assert_eq!(distributor.level_id.as_deref(), Some(default.id.as_str()));
    assert!(!distributor.level_manual);
}

#[tokio::test]
async fn default_level_cannot_be_deleted_and_assigned_level_is_locked() {
    let service = MemoryMemberDistribution::new();
    service.upsert_rule(rule()).await.unwrap();
    service.ensure_distributor("t1", "a").await.unwrap();
    service.upsert_level(level("l1", 1, true)).await.unwrap();
    service.upsert_level(level("l2", 2, false)).await.unwrap();
    service
        .set_member_level("t1", "a", Some("l2"))
        .await
        .unwrap();
    assert!(service.delete_level("t1", "l1").await.is_err());
    assert!(service.delete_level("t1", "l2").await.is_err());
    service.clear_manual_level("t1", "a").await.unwrap();
    assert!(service.delete_level("t1", "l2").await.is_ok());
}

#[tokio::test]
async fn validity_rules_are_enforced() {
    let service = MemoryMemberDistribution::new();
    let mut invalid = level("x", 3, false);
    invalid.min_direct_invites = None;
    assert!(service.upsert_level(invalid).await.is_err());
    let mut default_with_threshold = level("y", 1, true);
    default_with_threshold.min_team_size = Some(2);
    assert!(service.upsert_level(default_with_threshold).await.is_err());
}

#[tokio::test]
async fn level_identity_follows_id_when_rank_moves() {
    let service = MemoryMemberDistribution::new();
    service.upsert_level(level("l1", 1, true)).await.unwrap();
    service.upsert_level(level("l2", 2, false)).await.unwrap();

    let mut moved = level("l2", 3, false);
    moved.name = "Gold".into();
    let updated = service.upsert_level(moved).await.unwrap();
    assert_eq!(updated.id, "l2");
    assert_eq!(updated.rank, 3);
    assert_eq!(service.list_levels("t1").await.unwrap().len(), 2);

    assert!(service.upsert_level(level("l3", 3, false)).await.is_err());
}
