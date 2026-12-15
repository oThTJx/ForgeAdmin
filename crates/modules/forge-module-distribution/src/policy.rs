//! I/O-free commission policy: rate resolution by layer, mode and tier.
//!
//! Precedence (ADR-032): catalog exact level -> catalog generic (level null)
//! -> receiver level -> tenant rule. A reached row with `enabled = false`
//! skips the line; a null value falls through to the next layer.

use forge_module_distribution_api::{
    CatalogRuleMode, CommissionMode, DistributionCatalogRule, DistributionLevel, DistributionRule,
    Distributor, LevelProgress, RegionAgent,
};

pub fn level_for_member<'a>(
    levels: &'a [DistributionLevel],
    member: &Distributor,
) -> Option<&'a DistributionLevel> {
    levels
        .iter()
        .find(|row| {
            row.tenant_id == member.tenant_id
                && Some(&row.id) == member.level_id.as_ref()
                && row.enabled
        })
        .or_else(|| default_level_for(levels, &member.tenant_id))
}

pub fn default_level_for<'a>(
    levels: &'a [DistributionLevel],
    tenant_id: &str,
) -> Option<&'a DistributionLevel> {
    levels
        .iter()
        .find(|row| row.tenant_id == tenant_id && row.is_default && row.enabled)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateResolution {
    Skip,
    Rate { mode: CommissionMode, value: i64 },
}

pub fn tier_value(level: &DistributionLevel, mode: CommissionMode, tier: u8) -> Option<i64> {
    match (mode, tier) {
        (CommissionMode::Percent, 1) => level.first_bps.map(i64::from),
        (CommissionMode::Percent, 2) => level.second_bps.map(i64::from),
        (CommissionMode::Fixed, 1) => level.first_cents,
        (CommissionMode::Fixed, 2) => level.second_cents,
        (_, _) => None,
    }
}

pub fn rule_tier_value(rule: &DistributionRule, tier: u8) -> i64 {
    match (rule.commission_mode, tier) {
        (CommissionMode::Percent, 1) => i64::from(rule.first_bps),
        (CommissionMode::Percent, 2) => i64::from(rule.second_bps),
        (CommissionMode::Fixed, 1) => rule.first_cents,
        (CommissionMode::Fixed, 2) => rule.second_cents,
        (_, _) => 0,
    }
}

pub fn thresholds_met(level: &DistributionLevel, metrics: &LevelProgress) -> bool {
    level
        .min_commission_cents
        .map(|min| metrics.commission_cents >= min)
        .unwrap_or(true)
        && level
            .min_team_sales_cents
            .map(|min| metrics.team_sales_cents >= min)
            .unwrap_or(true)
        && level
            .min_direct_invites
            .map(|min| metrics.direct_invites >= i64::from(min))
            .unwrap_or(true)
        && level
            .min_team_size
            .map(|min| metrics.team_size >= i64::from(min))
            .unwrap_or(true)
}

/// Highest enabled level whose configured thresholds all hold.
pub fn target_level<'a>(
    levels: &'a [DistributionLevel],
    metrics: &LevelProgress,
) -> Option<&'a DistributionLevel> {
    levels
        .iter()
        .filter(|level| level.enabled && thresholds_met(level, metrics))
        .max_by_key(|level| level.rank)
}

/// Self-purchase value: level override first, then the tenant default.
pub fn self_rate(rule: &DistributionRule, level: Option<&DistributionLevel>) -> i64 {
    let mode = rule.commission_mode;
    let level_value = level.and_then(|level| match mode {
        CommissionMode::Percent => level.self_bps.map(i64::from),
        CommissionMode::Fixed => level.self_cents,
    });
    level_value.unwrap_or(match mode {
        CommissionMode::Percent => i64::from(rule.self_bps),
        CommissionMode::Fixed => rule.self_cents,
    })
}

/// Region agent rate: the assignment override first, then the tenant default.
pub fn region_rate(rule: &DistributionRule, agent: &RegionAgent) -> (CommissionMode, i64) {
    match (agent.mode, agent.bps, agent.cents) {
        (Some(CommissionMode::Percent), Some(bps), _) => {
            (CommissionMode::Percent, i64::from(bps))
        }
        (Some(CommissionMode::Fixed), _, Some(cents)) => (CommissionMode::Fixed, cents),
        _ => match rule.commission_mode {
            CommissionMode::Percent => (CommissionMode::Percent, i64::from(rule.region_bps)),
            CommissionMode::Fixed => (CommissionMode::Fixed, rule.region_cents),
        },
    }
}

pub fn tier_amount(mode: CommissionMode, value: i64, base_cents: i64, quantity: i64) -> i64 {
    let quantity = quantity.max(1);
    match mode {
        CommissionMode::Percent => base_cents.saturating_mul(value) / 10_000,
        CommissionMode::Fixed => value.saturating_mul(quantity),
    }
}

fn catalog_rate(
    row: &DistributionCatalogRule,
    tier: u8,
    tenant_mode: CommissionMode,
) -> Option<(CommissionMode, i64)> {
    let mode = match row.mode {
        CatalogRuleMode::Inherit => tenant_mode,
        CatalogRuleMode::Percent => CommissionMode::Percent,
        CatalogRuleMode::Fixed => CommissionMode::Fixed,
    };
    let value = match (mode, tier) {
        (CommissionMode::Percent, 1) => row.first_bps.map(i64::from),
        (CommissionMode::Percent, 2) => row.second_bps.map(i64::from),
        (CommissionMode::Fixed, 1) => row.first_cents,
        (CommissionMode::Fixed, 2) => row.second_cents,
        (_, _) => None,
    }?;
    Some((mode, value))
}

/// `layers` is ordered from strongest to weakest; callers pass
/// `[sku exact level, sku generic, product exact level, product generic]`.
pub fn resolve_tier_rate(
    tenant_mode: CommissionMode,
    tenant_rate: i64,
    level: Option<&DistributionLevel>,
    tier: u8,
    layers: &[Option<&DistributionCatalogRule>],
) -> RateResolution {
    for row in layers.iter().flatten().copied() {
        if !row.enabled {
            return RateResolution::Skip;
        }
        if let Some((mode, value)) = catalog_rate(row, tier, tenant_mode) {
            return RateResolution::Rate { mode, value };
        }
    }
    if let Some(level) = level {
        if let Some(value) = tier_value(level, tenant_mode, tier) {
            return RateResolution::Rate {
                mode: tenant_mode,
                value,
            };
        }
    }
    RateResolution::Rate {
        mode: tenant_mode,
        value: tenant_rate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_module_distribution_api::CatalogSubjectKind;

    fn level(first_bps: Option<i32>, second_bps: Option<i32>) -> DistributionLevel {
        DistributionLevel {
            id: "l2".into(),
            tenant_id: "t1".into(),
            name: "L2".into(),
            rank: 2,
            enabled: true,
            is_default: false,
            first_bps,
            second_bps,
            first_cents: None,
            second_cents: None,
            self_bps: None,
            self_cents: None,
            invite_reward_cents: None,
            min_commission_cents: None,
            min_team_sales_cents: None,
            min_direct_invites: Some(1),
            min_team_size: None,
            updated_at_unix_ms: 0,
        }
    }

    fn catalog(
        mode: CatalogRuleMode,
        bps: Option<i32>,
        cents: Option<i64>,
        enabled: bool,
    ) -> DistributionCatalogRule {
        DistributionCatalogRule {
            id: "c1".into(),
            tenant_id: "t1".into(),
            source_module: "mall".into(),
            subject_kind: CatalogSubjectKind::Sku,
            subject_id: "s1".into(),
            level_id: None,
            enabled,
            mode,
            first_bps: bps,
            second_bps: bps,
            first_cents: cents,
            second_cents: cents,
            updated_at_unix_ms: 0,
        }
    }

    #[test]
    fn sku_overrides_level_and_tenant() {
        let lv = level(Some(2000), Some(800));
        let sku = catalog(CatalogRuleMode::Percent, Some(3000), None, true);
        let resolved =
            resolve_tier_rate(CommissionMode::Percent, 1000, Some(&lv), 1, &[Some(&sku)]);
        assert_eq!(
            resolved,
            RateResolution::Rate {
                mode: CommissionMode::Percent,
                value: 3000
            }
        );
    }

    #[test]
    fn disabled_catalog_skips() {
        let lv = level(Some(2000), Some(800));
        let sku = catalog(CatalogRuleMode::Percent, None, None, false);
        assert_eq!(
            resolve_tier_rate(CommissionMode::Percent, 1000, Some(&lv), 1, &[Some(&sku)]),
            RateResolution::Skip
        );
    }

    #[test]
    fn null_value_inherits_level_then_tenant() {
        let lv = level(None, Some(900));
        let sku = catalog(CatalogRuleMode::Percent, None, None, true);
        assert_eq!(
            resolve_tier_rate(CommissionMode::Percent, 1000, Some(&lv), 2, &[Some(&sku)]),
            RateResolution::Rate {
                mode: CommissionMode::Percent,
                value: 900
            }
        );
        assert_eq!(
            resolve_tier_rate(CommissionMode::Percent, 700, None, 2, &[None, None]),
            RateResolution::Rate {
                mode: CommissionMode::Percent,
                value: 700
            }
        );
    }

    #[test]
    fn fixed_mode_multiplies_quantity() {
        assert_eq!(tier_amount(CommissionMode::Fixed, 500, 10_000, 2), 1_000);
        assert_eq!(tier_amount(CommissionMode::Percent, 1000, 10_000, 2), 1_000);
        assert_eq!(tier_amount(CommissionMode::Percent, 1000, 9_999, 1), 999);
        assert_eq!(tier_amount(CommissionMode::Fixed, 0, 10_000, 3), 0);
    }

    #[test]
    fn explicit_fixed_catalog_switches_mode() {
        let row = catalog(CatalogRuleMode::Fixed, None, Some(250), true);
        assert_eq!(
            resolve_tier_rate(CommissionMode::Percent, 1000, None, 1, &[Some(&row)]),
            RateResolution::Rate {
                mode: CommissionMode::Fixed,
                value: 250
            }
        );
    }
}
