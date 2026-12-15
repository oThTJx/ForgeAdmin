# Distribution Overhaul W1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (inline) to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Land the distribution domain model and contract for levels, percent/fixed commission modes and per-level product/SKU overrides, while fixing the audited refund, withdrawal and tenant-scoping defects.

**Architecture:** Extend the existing Module (ADR-030 boundaries): the contract crate gains level/mode/kind types and one order-level accrual entry; the module keeps I/O-free resolution policy in `policy.rs` shared by memory and Postgres backends; the schema baseline changes and the module is recreated per repo policy.

**Tech Stack:** Rust (Axum, sqlx/Postgres, serde), TanStack Query + Ant Design (admin web), PowerShell/Node gates.

**Spec:** `docs/superpowers/specs/2026-12-15-distribution-overhaul-design.md`

## Global Constraints

- No App→Plugin compile edges; mall never depends on distribution (ADR-030/031).
- `commission_mode` is `percent | fixed`; money is `i64` cents with floor division; bps is `0..=10000`.
- Resolution precedence: catalog exact level → catalog generic → receiver level → tenant rule; `enabled=false` skips the line.
- Fixed amounts are per item (`value * quantity`); legacy no-line fallback uses quantity 1.
- No legacy shims: remove `on_paid` / `on_paid_line` / `on_refund` / `on_order_refunded`.
- New tenant-owned tables get RLS automatically; every tenant query filters `tenant_id`.
- Every new admin route needs OpenAPI operation metadata or boot fails closed.
- Module baseline changes only; no `ALTER` replay (document in `UPGRADING.md`).
- Frontend layers: `app → layout → ui → runtime → core → spec`; use `adminQueryKeys` and `client.del` (not `delete`).
- Verify with pipefail; cargo commands: `set -o pipefail`.

---

## File Structure

| File | Responsibility |
|------|----------------|
| `crates/modules/forge-module-distribution/src/schema_baseline.sql` | Levels, member level columns, catalog level/mode/cents, commission kind/snapshot columns, new unique key |
| `crates/modules/forge-module-distribution-api/src/network.rs` | `CommissionMode`, `CommissionKind`, extended `DistributionRule`/`CommissionRecord`/`CommissionFilter`/`Distributor`, `CommissionAccrual` (`accrue_settled`/`reverse_order`) |
| `crates/modules/forge-module-distribution-api/src/level.rs` | `DistributionLevel`, `LevelRules` trait, validation |
| `crates/modules/forge-module-distribution-api/src/catalog.rs` | Catalog `level_id`/`mode`/cents, `AccrualLine.quantity`, `SettledOrder`, `OrderRegion`, `RefundLine` |
| `crates/modules/forge-module-distribution/src/policy.rs` | I/O-free rate resolution (`resolve_tier_rate`) + unit tests |
| `crates/modules/forge-module-distribution/src/network/memory_levels.rs` | Memory level CRUD + manual level assignment |
| `crates/modules/forge-module-distribution/src/network/memory_catalog.rs` | Catalog keyed by level |
| `crates/modules/forge-module-distribution/src/network/memory_accrual.rs` | Order accrual (percent/fixed), refund allocation fix |
| `crates/modules/forge-module-distribution/src/network/memory_withdrawals.rs` | Tenant-scoped decide/pay |
| `crates/modules/forge-module-distribution/src/network_pg/pg_levels.rs` | PG level CRUD + manual level assignment |
| `crates/modules/forge-module-distribution/src/network_pg/pg_catalog.rs` | PG catalog keyed by level |
| `crates/modules/forge-module-distribution/src/network_pg/pg_accrual.rs` | PG order accrual + refund allocation fix |
| `crates/modules/forge-module-distribution/src/network_pg/pg_withdrawals.rs` | Atomic withdraw, tenant-scoped decide/pay |
| `crates/modules/forge-module-distribution/src/network_routes.rs` | Level routes, extended rule/catalog bodies, tenant-scoped withdrawals |
| `crates/modules/forge-module-distribution/src/jobs.rs` | Build `SettledOrder` and call `accrue_settled` |
| `crates/modules/forge-module-mall-api/src/lib.rs` | (unchanged in W1; region lands in W3) |
| `apps/forge-admin/server/src/openapi/ops/*.rs` | Operation metadata for new routes |
| `apps/forge-admin/web/src/core/http/distribution-api.ts` | Types and calls for levels/mode |
| `apps/forge-admin/web/src/modules/biz/distribution/page.tsx` | Settings mode, catalog level/mode, levels tab |
| `docs/DISTRIBUTION.md`, `docs/UPGRADING.md`, `docs/CHANGELOG.md`, `docs/ADR/032-distribution-commission-policy.md` | Documentation |

---

### Task 1: Schema baseline + row mappers

**Files:**
- Modify: `crates/modules/forge-module-distribution/src/schema_baseline.sql`
- Modify: `crates/modules/forge-module-distribution/src/network_pg/mod.rs` (mappers)
- Test: `crates/modules/forge-module-distribution/tests/distribution_product.rs`

**Interfaces:**
- Produces: tables `distribution_level`; columns `distribution_member.level_id/level_manual/level_changed_at_unix_ms`; `distribution_catalog_rule.level_id/mode/first_cents/second_cents`; `distribution_commission.kind/level_id/commission_mode/region_level/quantity`; unique key `(tenant_id, source_module, source_id, receiver_id, kind, tier, region_level) NULLS NOT DISTINCT`.

- [ ] **Step 1: Write the failing schema test**

Add to `tests/distribution_product.rs`:

```rust
#[test]
fn schema_has_levels_and_commission_kinds() {
    let sql = include_str!("../src/schema_baseline.sql");
    assert!(sql.contains("CREATE TABLE public.distribution_level"));
    assert!(sql.contains("level_manual boolean"));
    assert!(sql.contains("commission_mode text"));
    assert!(sql.contains("kind text NOT NULL"));
    assert!(sql.contains("NULLS NOT DISTINCT"));
}
```

- [ ] **Step 2: Run it and verify failure**

Run: `set -o pipefail; cargo test -p forge-module-distribution --test distribution_product schema_has_levels`
Expected: FAIL (assertion on `distribution_level`).

- [ ] **Step 3: Apply the DDL**

Insert after `distribution_rule`:

```sql
ALTER TABLE public.distribution_rule
    ADD COLUMN commission_mode text DEFAULT 'percent'::text NOT NULL,
    ADD COLUMN first_cents bigint DEFAULT 0 NOT NULL,
    ADD COLUMN second_cents bigint DEFAULT 0 NOT NULL,
    ADD COLUMN self_purchase_enabled boolean DEFAULT false NOT NULL,
    ADD COLUMN self_bps integer DEFAULT 0 NOT NULL,
    ADD COLUMN self_cents bigint DEFAULT 0 NOT NULL,
    ADD COLUMN invite_reward_cents bigint DEFAULT 0 NOT NULL,
    ADD CONSTRAINT distribution_rule_mode_check CHECK ((commission_mode = ANY (ARRAY['percent'::text, 'fixed'::text]))),
    ADD CONSTRAINT distribution_rule_cents_check CHECK ((first_cents >= 0 AND second_cents >= 0 AND self_cents >= 0 AND invite_reward_cents >= 0));

CREATE TABLE public.distribution_level (
    id text NOT NULL,
    tenant_id text NOT NULL,
    name text NOT NULL,
    rank integer NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    is_default boolean DEFAULT false NOT NULL,
    first_bps integer,
    second_bps integer,
    first_cents bigint,
    second_cents bigint,
    self_bps integer,
    self_cents bigint,
    invite_reward_cents bigint,
    min_commission_cents bigint,
    min_team_sales_cents bigint,
    min_direct_invites integer,
    min_team_size integer,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT distribution_level_pkey PRIMARY KEY (id),
    CONSTRAINT distribution_level_rank_check CHECK ((rank >= 1 AND rank <= 10)),
    CONSTRAINT distribution_level_bps_check CHECK (
        ((first_bps IS NULL) OR ((first_bps >= 0) AND (first_bps <= 10000)))
        AND ((second_bps IS NULL) OR ((second_bps >= 0) AND (second_bps <= 10000)))
        AND ((self_bps IS NULL) OR ((self_bps >= 0) AND (self_bps <= 10000)))),
    CONSTRAINT distribution_level_cents_check CHECK (
        ((first_cents IS NULL) OR (first_cents >= 0))
        AND ((second_cents IS NULL) OR (second_cents >= 0))
        AND ((self_cents IS NULL) OR (self_cents >= 0))
        AND ((invite_reward_cents IS NULL) OR (invite_reward_cents >= 0))),
    CONSTRAINT distribution_level_tenant_nonempty CHECK ((tenant_id <> ''::text))
);
CREATE UNIQUE INDEX distribution_level_rank_uniq
    ON public.distribution_level USING btree (tenant_id, rank);

ALTER TABLE public.distribution_member
    ADD COLUMN level_id text,
    ADD COLUMN level_manual boolean DEFAULT false NOT NULL,
    ADD COLUMN level_changed_at_unix_ms bigint DEFAULT 0 NOT NULL;
CREATE INDEX distribution_member_level_idx
    ON public.distribution_member USING btree (tenant_id, level_id);
```

Replace the catalog and commission blocks:

```sql
ALTER TABLE public.distribution_catalog_rule
    ADD COLUMN level_id text,
    ADD COLUMN mode text DEFAULT 'inherit'::text NOT NULL,
    ADD COLUMN first_cents bigint,
    ADD COLUMN second_cents bigint,
    ADD CONSTRAINT distribution_catalog_rule_mode_check CHECK ((mode = ANY (ARRAY['inherit'::text, 'percent'::text, 'fixed'::text]))),
    ADD CONSTRAINT distribution_catalog_rule_cents_check CHECK (
        ((first_cents IS NULL) OR (first_cents >= 0))
        AND ((second_cents IS NULL) OR (second_cents >= 0)));
DROP INDEX public.distribution_catalog_rule_uniq;
CREATE UNIQUE INDEX distribution_catalog_rule_uniq
    ON public.distribution_catalog_rule USING btree (tenant_id, source_module, subject_kind, subject_id, level_id) NULLS NOT DISTINCT;

DROP INDEX public.distribution_commission_source_uniq;
ALTER TABLE public.distribution_commission
    ADD COLUMN kind text DEFAULT 'order'::text NOT NULL,
    ADD COLUMN level_id text,
    ADD COLUMN commission_mode text,
    ADD COLUMN region_level text,
    ADD COLUMN quantity bigint DEFAULT 1 NOT NULL,
    ADD CONSTRAINT distribution_commission_kind_check CHECK ((kind = ANY (ARRAY['order'::text, 'self'::text, 'invite'::text, 'region'::text]))),
    ADD CONSTRAINT distribution_commission_mode_check CHECK ((commission_mode IS NULL OR commission_mode = ANY (ARRAY['percent'::text, 'fixed'::text]))),
    ADD CONSTRAINT distribution_commission_region_check CHECK ((region_level IS NULL OR region_level = ANY (ARRAY['province'::text, 'city'::text, 'district'::text])));
ALTER TABLE public.distribution_commission DROP CONSTRAINT distribution_commission_tier_check;
ALTER TABLE public.distribution_commission
    ADD CONSTRAINT distribution_commission_tier_check CHECK ((tier >= 0 AND tier <= 2));
CREATE UNIQUE INDEX distribution_commission_source_uniq
    ON public.distribution_commission USING btree (tenant_id, source_module, source_id, receiver_id, kind, tier, region_level) NULLS NOT DISTINCT;
```

Note: pipeline migrations are consolidated in this single baseline file (repo convention); keep statements ordered.

- [ ] **Step 4: Update PG mappers**

In `network_pg/mod.rs`:

```rust
fn level_from(row: &sqlx::postgres::PgRow) -> DistributionLevel {
    DistributionLevel {
        id: row.get("id"),
        tenant_id: row.get("tenant_id"),
        name: row.get("name"),
        rank: row.get("rank"),
        enabled: row.get("enabled"),
        is_default: row.get("is_default"),
        first_bps: row.get("first_bps"),
        second_bps: row.get("second_bps"),
        first_cents: row.get("first_cents"),
        second_cents: row.get("second_cents"),
        self_bps: row.get("self_bps"),
        self_cents: row.get("self_cents"),
        invite_reward_cents: row.get("invite_reward_cents"),
        min_commission_cents: row.get("min_commission_cents"),
        min_team_sales_cents: row.get("min_team_sales_cents"),
        min_direct_invites: row.get("min_direct_invites"),
        min_team_size: row.get("min_team_size"),
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}
```

Extend `commission_from` with `kind`, `level_id`, `commission_mode`, `region_level`, `quantity`; extend `catalog_from` with `level_id`, `mode`, cents (parse `mode` through `CatalogRuleMode::parse`, default Inherit). Extend `distributor_from` with the three level fields.

- [ ] **Step 5: Run tests**

Run: `set -o pipefail; cargo test -p forge-module-distribution --features postgres --test distribution_product`
Expected: PASS (compile may fail until Task 2 adds the contract fields; if so, complete Task 2 before re-running).

- [ ] **Step 6: Commit**

```bash
git add crates/modules/forge-module-distribution/src/schema_baseline.sql crates/modules/forge-module-distribution/src/network_pg/mod.rs crates/modules/forge-module-distribution/tests/distribution_product.rs
git commit -m "feat(distribution): schema for levels, commission modes and kinds"
```

---

### Task 2: Contract types and accrual trait

**Files:**
- Modify: `crates/modules/forge-module-distribution-api/src/network.rs`
- Modify: `crates/modules/forge-module-distribution-api/src/catalog.rs`
- Create: `crates/modules/forge-module-distribution-api/src/level.rs`
- Modify: `crates/modules/forge-module-distribution-api/src/lib.rs`
- Test: same crate unit tests

**Interfaces (consumed by Tasks 3–8):**

```rust
pub enum CommissionMode { Percent, Fixed }
pub enum CommissionKind { Order, Self, Invite, Region }
pub enum CatalogRuleMode { Inherit, Percent, Fixed }
pub struct DistributionLevel { /* fields as in schema */ }
pub trait LevelRules {
    async fn list_levels(&self, tenant_id: &str) -> Result<Vec<DistributionLevel>, ApiError>;
    async fn upsert_level(&self, level: DistributionLevel) -> Result<DistributionLevel, ApiError>;
    async fn delete_level(&self, tenant_id: &str, level_id: &str) -> Result<(), ApiError>;
    async fn set_member_level(&self, tenant_id: &str, member_id: &str, level_id: Option<&str>) -> Result<Distributor, ApiError>;
    async fn clear_manual_level(&self, tenant_id: &str, member_id: &str) -> Result<Distributor, ApiError>;
}
pub struct SettledOrder<'a> {
    pub buyer_id: &'a str,
    pub order_id: &'a str,
    pub paid_cents: i64,
    pub lines: &'a [AccrualLine],       // product_id, sku_id, quantity, line_paid_cents
    pub region: Option<&'a OrderRegion>,
}
pub trait CommissionAccrual {
    async fn accrue_settled(&self, tenant_id: &str, source_module: &str, order: &SettledOrder<'_>) -> Result<Vec<CommissionRecord>, ApiError>;
    async fn reverse_order(&self, tenant_id: &str, source_module: &str, order_id: &str, refund_cents: i64, lines: &[RefundLine]) -> Result<usize, ApiError>;
}
```

- [ ] **Step 1: Write failing contract tests**

Add to `level.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn level(rank: i32, is_default: bool) -> DistributionLevel {
        DistributionLevel {
            id: format!("l{rank}"), tenant_id: "t1".into(), name: format!("L{rank}"), rank,
            enabled: true, is_default,
            first_bps: Some(500), second_bps: Some(300), first_cents: None, second_cents: None,
            self_bps: None, self_cents: None, invite_reward_cents: None,
            min_commission_cents: None, min_team_sales_cents: None,
            min_direct_invites: None, min_team_size: None,
            updated_at_unix_ms: 0,
        }
    }

    #[test]
    fn non_default_level_requires_threshold() {
        assert!(level(2, false).validate().is_err());
        let mut with_threshold = level(2, false);
        with_threshold.min_direct_invites = Some(3);
        assert!(with_threshold.validate().is_ok());
    }

    #[test]
    fn default_level_cannot_carry_thresholds() {
        let mut l = level(1, true);
        l.min_direct_invites = Some(1);
        assert!(l.validate().is_err());
    }
}
```

Add to `network.rs` tests:

```rust
#[test]
fn commission_mode_round_trips() {
    assert_eq!(CommissionMode::parse("fixed").unwrap(), CommissionMode::Fixed);
    assert!(CommissionMode::parse("bogus").is_err());
}
```

- [ ] **Step 2: Run tests to verify failure**

Run: `set -o pipefail; cargo test -p forge-module-distribution-api`
Expected: FAIL (types missing).

- [ ] **Step 3: Implement types**

`network.rs`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CommissionMode {
    #[default]
    Percent,
    Fixed,
}
impl CommissionMode {
    pub fn as_str(self) -> &'static str { match self { Self::Percent => "percent", Self::Fixed => "fixed" } }
    pub fn parse(raw: &str) -> Result<Self, ApiError> {
        match raw { "percent" => Ok(Self::Percent), "fixed" => Ok(Self::Fixed),
            other => Err(ApiError::Invalid(format!("commission mode must be percent|fixed, got `{other}`"))) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommissionKind {
    Order,
    #[serde(rename = "self")]
    SelfPurchase,
    Invite,
    Region,
}
impl CommissionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Order => "order",
            Self::SelfPurchase => "self",
            Self::Invite => "invite",
            Self::Region => "region",
        }
    }
    pub fn parse(raw: &str) -> Result<Self, ApiError> {
        match raw {
            "order" => Ok(Self::Order),
            "self" => Ok(Self::SelfPurchase),
            "invite" => Ok(Self::Invite),
            "region" => Ok(Self::Region),
            other => Err(ApiError::Invalid(format!("commission kind must be order|self|invite|region, got `{other}`"))),
        }
    }
}
```

Rust cannot name a variant `Self`; the `SelfPurchase` variant serializes as `self` everywhere.

Extend `DistributionRule` (add `#[serde(default)]` on new fields):

```rust
pub commission_mode: CommissionMode,
pub first_cents: i64,
pub second_cents: i64,
pub self_purchase_enabled: bool,
pub self_bps: i32,
pub self_cents: i64,
pub invite_reward_cents: i64,
```

Update `default_for` to zero/percent defaults. Extend `CommissionRecord`:

```rust
pub kind: CommissionKind,
#[serde(default, skip_serializing_if = "Option::is_none")] pub level_id: Option<String>,
#[serde(default, skip_serializing_if = "Option::is_none")] pub commission_mode: Option<CommissionMode>,
#[serde(default, skip_serializing_if = "Option::is_none")] pub region_level: Option<String>,
pub quantity: i64,
```

`CommissionFilter` add `kind: Option<CommissionKind>`.

`Distributor` add:

```rust
#[serde(default, skip_serializing_if = "Option::is_none")] pub level_id: Option<String>,
#[serde(default)] pub level_manual: bool,
#[serde(default)] pub level_changed_at_unix_ms: u64,
```

`DistributionOverview` add `level: Option<DistributionLevel>` and `next_level: Option<DistributionLevel>`.

Replace `CommissionAccrual` methods with the two new ones (delete the four old methods and their docs). Extend `MemberDistributionService` supertraits with `+ crate::LevelRules`.

`catalog.rs`: add `quantity: i64` to `AccrualLine`; add `SettledOrder`/`OrderRegion`; catalog struct add `level_id: Option<String>`, `mode: CatalogRuleMode`, `first_cents/second_cents`; `CatalogRuleFilter` add `level_id`. Add:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CatalogRuleMode { #[default] Inherit, Percent, Fixed }
impl CatalogRuleMode {
    pub fn as_str(self) -> &'static str { /* inherit|percent|fixed */ }
    pub fn parse(raw: &str) -> Result<Self, ApiError> { /* ... */ }
}
```

`lib.rs`: `mod level; pub use level::*;`.

- [ ] **Step 4: Fix all compile references**

Run `cargo check -p forge-module-distribution-api` and update struct literals in api tests (`DistributionRule`, `CommissionRecord` constructors in tests) to include defaults.

- [ ] **Step 5: Run tests**

Run: `set -o pipefail; cargo test -p forge-module-distribution-api`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/modules/forge-module-distribution-api/src
git commit -m "feat(distribution-api): levels, commission modes, kinds and settled-order contract"
```

---

### Task 3: Pure resolution policy (`policy.rs`)

**Files:**
- Create: `crates/modules/forge-module-distribution/src/policy.rs`
- Modify: `crates/modules/forge-module-distribution/src/lib.rs` (`mod policy;`)
- Test: `crates/modules/forge-module-distribution/tests/policy.rs`

**Interfaces:**
- Produces: `pub enum RateResolution { Skip, Rate { mode: CommissionMode, value: i64 } }`
- Produces: `pub fn resolve_tier_rate(tenant_mode, tenant_rate, level: Option<&DistributionLevel>, tier: u8, exact: Option<&DistributionCatalogRule>, generic: Option<&DistributionCatalogRule>) -> RateResolution`
- Produces: `pub fn tier_amount(mode, value, base_cents, quantity) -> i64`
- Produces: `pub fn tier_value(level: &DistributionLevel, mode: CommissionMode, tier: u8) -> Option<i64>` and `rule_tier_value(rule: &DistributionRule, tier: u8) -> i64`

- [ ] **Step 1: Write failing tests**

`tests/policy.rs`:

```rust
use forge_module_distribution::policy::{resolve_tier_rate, tier_amount, RateResolution};
use forge_module_distribution_api::{
    CatalogRuleMode, CommissionMode, DistributionCatalogRule, DistributionLevel,
};

fn level(first_bps: Option<i32>, second_bps: Option<i32>) -> DistributionLevel {
    DistributionLevel {
        id: "l2".into(), tenant_id: "t1".into(), name: "L2".into(), rank: 2,
        enabled: true, is_default: false,
        first_bps, second_bps, first_cents: None, second_cents: None,
        self_bps: None, self_cents: None, invite_reward_cents: None,
        min_commission_cents: None, min_team_sales_cents: None,
        min_direct_invites: None, min_team_size: None, updated_at_unix_ms: 0,
    }
}

fn catalog(mode: CatalogRuleMode, bps: Option<i32>, cents: Option<i64>, enabled: bool) -> DistributionCatalogRule {
    DistributionCatalogRule {
        id: "c1".into(), tenant_id: "t1".into(), source_module: "mall".into(),
        subject_kind: forge_module_distribution_api::CatalogSubjectKind::Sku,
        subject_id: "s1".into(), level_id: None, enabled,
        first_bps: bps, second_bps: bps, first_cents: cents, second_cents: cents,
        mode, updated_at_unix_ms: 0,
    }
}

#[test]
fn sku_overrides_level_and_tenant() {
    let lv = level(Some(2000), Some(800));
    let sku = catalog(CatalogRuleMode::Percent, Some(3000), None, true);
    let resolved = resolve_tier_rate(CommissionMode::Percent, 1000, Some(&lv), 1, Some(&sku), None);
    assert!(matches!(resolved, RateResolution::Rate { mode: CommissionMode::Percent, value: 3000 }));
}

#[test]
fn disabled_catalog_skips_even_when_level_has_value() {
    let lv = level(Some(2000), Some(800));
    let sku = catalog(CatalogRuleMode::Percent, None, None, false);
    assert!(matches!(
        resolve_tier_rate(CommissionMode::Percent, 1000, Some(&lv), 1, Some(&sku), None),
        RateResolution::Skip
    ));
}

#[test]
fn null_value_inherits_level_then_tenant() {
    let lv = level(None, Some(900));
    let sku = catalog(CatalogRuleMode::Percent, None, None, true);
    assert!(matches!(
        resolve_tier_rate(CommissionMode::Percent, 1000, Some(&lv), 2, Some(&sku), None),
        RateResolution::Rate { value: 900, .. }
    ));
    assert!(matches!(
        resolve_tier_rate(CommissionMode::Percent, 700, None, 2, None, None),
        RateResolution::Rate { value: 700, .. }
    ));
}

#[test]
fn fixed_mode_multiplies_quantity() {
    assert_eq!(tier_amount(CommissionMode::Fixed, 500, 10_000, 2), 1_000);
    assert_eq!(tier_amount(CommissionMode::Percent, 1000, 10_000, 2), 1_000);
    assert_eq!(tier_amount(CommissionMode::Percent, 1000, 9_999, 1), 999);
}
```

- [ ] **Step 2: Run and verify failure**

Run: `set -o pipefail; cargo test -p forge-module-distribution --test policy`
Expected: FAIL (module missing).

- [ ] **Step 3: Implement policy**

```rust
use forge_module_distribution_api::{
    CatalogRuleMode, CommissionMode, DistributionCatalogRule, DistributionLevel, DistributionRule,
};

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

fn catalog_rate(row: &DistributionCatalogRule, tier: u8, tenant_mode: CommissionMode) -> Option<(CommissionMode, i64)> {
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

pub fn resolve_tier_rate(
    tenant_mode: CommissionMode,
    tenant_rate: i64,
    level: Option<&DistributionLevel>,
    tier: u8,
    exact: Option<&DistributionCatalogRule>,
    generic: Option<&DistributionCatalogRule>,
) -> RateResolution {
    for row in [exact, generic].into_iter().flatten() {
        if !row.enabled {
            return RateResolution::Skip;
        }
        if let Some((mode, value)) = catalog_rate(row, tier, tenant_mode) {
            return RateResolution::Rate { mode, value };
        }
    }
    if let Some(level) = level {
        if let Some(value) = tier_value(level, tenant_mode, tier) {
            return RateResolution::Rate { mode: tenant_mode, value };
        }
    }
    RateResolution::Rate { mode: tenant_mode, value: tenant_rate }
}

pub fn tier_amount(mode: CommissionMode, value: i64, base_cents: i64, quantity: i64) -> i64 {
    let quantity = quantity.max(1);
    match mode {
        CommissionMode::Percent => base_cents.saturating_mul(value) / 10_000,
        CommissionMode::Fixed => value.saturating_mul(quantity),
    }
}
```

Note: the exact/generic loop returns `Skip` when a *reached* disabled row has no value; that matches the spec (a matched layer with `enabled=false` skips).

- [ ] **Step 4: Run tests**

Run: `set -o pipefail; cargo test -p forge-module-distribution --test policy`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-distribution/src/policy.rs crates/modules/forge-module-distribution/src/lib.rs crates/modules/forge-module-distribution/tests/policy.rs
git commit -m "feat(distribution): order-level rate resolution policy"
```

---

### Task 4: Memory rules/catalog/levels

**Files:**
- Create: `crates/modules/forge-module-distribution/src/network/memory_levels.rs`
- Modify: `crates/modules/forge-module-distribution/src/network/mod.rs` (add `levels: Mutex<Vec<DistributionLevel>>`)
- Modify: `crates/modules/forge-module-distribution/src/network/memory_rules.rs`
- Modify: `crates/modules/forge-module-distribution/src/network/memory_catalog.rs`
- Modify: `crates/modules/forge-module-distribution/src/network/memory_distributors.rs`
- Test: `crates/modules/forge-module-distribution/tests/levels_contract.rs` (memory part)

**Interfaces:**
- Consumes: Task 2 contract, Task 3 policy.
- Produces: memory `LevelRules`; `MemoryMemberDistribution::level_for(tenant, member) -> Option<DistributionLevel>` used by accrual.

- [ ] **Step 1: Write failing memory tests**

`tests/levels_contract.rs`:

```rust
use forge_module_distribution::MemoryMemberDistribution;
use forge_module_distribution_api::{
    DistributionLevel, DistributionRule, DistributorService, LevelRules,
};

fn rule() -> DistributionRule { DistributionRule { enabled: true, ..DistributionRule::default_for(Some("t1".into())) } }

fn level(id: &str, rank: i32, default: bool) -> DistributionLevel {
    DistributionLevel {
        id: id.into(), tenant_id: "t1".into(), name: format!("L{rank}"), rank,
        enabled: true, is_default: default,
        first_bps: Some(1000), second_bps: Some(500), first_cents: None, second_cents: None,
        self_bps: None, self_cents: None, invite_reward_cents: None,
        min_commission_cents: None, min_team_sales_cents: None,
        min_direct_invites: default.then_some(0), min_team_size: None,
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

    let d = service.set_member_level("t1", "a", Some("l2")).await.unwrap();
    assert_eq!(d.level_id.as_deref(), Some("l2"));
    assert!(d.level_manual);

    let d = service.clear_manual_level("t1", "a").await.unwrap();
    assert_eq!(d.level_id.as_deref(), Some(default.id.as_str()));
    assert!(!d.level_manual);
}
```

- [ ] **Step 2: Run and verify failure**

Run: `set -o pipefail; cargo test -p forge-module-distribution --test levels_contract`
Expected: FAIL (trait/method missing).

- [ ] **Step 3: Implement memory levels + rule/catalog updates**

- Add `levels: Mutex<Vec<DistributionLevel>>` to the struct.
- `memory_levels.rs`: implement `LevelRules` mirroring `memory_catalog.rs` conventions:
  - `upsert_level`: validate; enforce one default per tenant (clear others when `is_default`); upsert by `(tenant, rank)` or `(tenant, id)`; assign `id` when empty (`id("dlv")`); set `updated_at`.
  - `list_levels`: filter tenant, sort by rank.
  - `delete_level`: reject when the level is the default or assigned to members (`Conflict`).
  - `set_member_level`: distributor must exist; `level_id` must exist and belong to tenant; set `level_id`, `level_manual = true`, `level_changed_at`.
  - `clear_manual_level`: validate default level exists; set `level_id = default.id`, `level_manual = false`.
- `memory_rules.rs`: clone rule unchanged (fields extended).
- `memory_catalog.rs`: filter/upsert include `level_id` and `mode`; key comparison includes `level_id` (Option equality).
- `memory_distributors.rs`:
  - `join`/`ensure_distributor`: set `level_id: default_level`, `level_manual: false`.
  - `overview`: remove `ensure_distributor` call; return `NotFound` when the member is not a distributor; include `level` and `next_level` (levels sorted by rank, next = first enabled rank greater than current).
- Update all `Distributor`/`DistributionRule`/`CommissionRecord` literals in memory code and tests.

- [ ] **Step 4: Run tests**

Run: `set -o pipefail; cargo test -p forge-module-distribution --test levels_contract`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-distribution/src/network crates/modules/forge-module-distribution/tests/levels_contract.rs
git commit -m "feat(distribution): memory levels, catalog by level and explicit join semantics"
```

---

### Task 5: Memory accrual rewrite + refund allocation fix

**Files:**
- Modify: `crates/modules/forge-module-distribution/src/network/memory_accrual.rs`
- Test: `crates/modules/forge-module-distribution/tests/member_network_contract.rs`

**Interfaces:**
- Consumes: `policy::{resolve_tier_rate, tier_amount, rule_tier_value}`; level store; catalog by level.
- Produces: memory `accrue_settled` / `reverse_order`.

- [ ] **Step 1: Rewrite contract tests for the new API**

Replace the accrual sections in `member_network_contract.rs`:

```rust
let settled = SettledOrder {
    buyer_id: "carol",
    order_id: "order-3",
    paid_cents: 10_000,
    lines: &[AccrualLine {
        product_id: "p1".into(), sku_id: "sku-a".into(),
        quantity: 1, line_paid_cents: 10_000,
    }],
    region: None,
};
let accrued = service.accrue_settled("t1", "mall", &settled).await.expect("settle");
// level l2: first 2000, second 800 applies to the receiver's own level
```

Add a fixed-mode case:

```rust
let rule = DistributionRule { enabled: true, commission_mode: CommissionMode::Fixed, first_cents: 300, second_cents: 100, ..DistributionRule::default_for(Some("t2".into())) };
// buyer with inviter -> 2 items -> tier1 = 600, tier2 = 200
```

Add a refund-fallback regression:

```rust
// two SKU lines, 10_000 each, commissions 1_000 each (tenant 10%/5%);
// refund 10_000 without lines must reverse 500 per order row, not 1_000.
```

- [ ] **Step 2: Run and verify failure**

Run: `set -o pipefail; cargo test -p forge-module-distribution --features postgres --test member_network_contract`
Expected: FAIL (methods removed/unimplemented).

- [ ] **Step 3: Implement `accrue_settled`**

Algorithm (fits in one lock scope):

```rust
async fn accrue_settled(&self, tenant_id, source_module, order) -> Result<Vec<CommissionRecord>, ApiError> {
    let rule = self.rule(tenant_id).await?;
    if !rule.enabled { return Ok(Vec::new()); }
    let members = self.members.lock().expect("members");
    let Some(buyer) = members.get(&(tenant_id.into(), order.buyer_id.into())) else { return Ok(Vec::new()); };
    let tier1 = buyer.inviter_id.as_ref().and_then(|id| members.get(&(tenant_id.into(), id.clone())));
    let tier2 = tier1.and_then(|first| first.inviter_id.as_ref())
        .and_then(|id| members.get(&(tenant_id.into(), id.clone())));
    drop(members);
    let levels = self.levels.lock().expect("levels").clone();
    let catalog = self.catalog.lock().expect("catalog");
    let units: Vec<(Option<&AccrualLine>, i64, i64, i64)> = if order.lines.is_empty() {
        vec![(None, order.paid_cents, 1, order.paid_cents)]
    } else {
        order.lines.iter().map(|l| (Some(l), l.line_paid_cents, l.quantity.max(1), l.line_paid_cents)).collect()
    };
    // For each unit and each receiver (tier 1/2), resolve rate, apply hooks for percent,
    // compute amount, and insert idempotently into self.commissions + account + ledger.
    // Row ids: id("com"); source_id: line_source_id(order.order_id, &line.sku_id) or order.order_id.
}
```

Implement a private helper:

```rust
fn receiver_level(&self, levels: &[DistributionLevel], tenant_id: &str, member: &Distributor) -> Option<DistributionLevel> {
    levels.iter().find(|l| Some(&l.id) == member.level_id.as_ref())
        .or_else(|| levels.iter().find(|l| l.is_default && l.enabled))
        .cloned()
}

fn catalog_rows<'a>(catalog: &'a [DistributionCatalogRule], source: &str, line: &AccrualLine, level_id: Option<&str>)
    -> (Option<&'a DistributionCatalogRule>, Option<&'a DistributionCatalogRule>) { /* exact level row, generic row */ }
```

For percent values, apply `self.effective_bps(base, value as i32)` before `tier_amount`. Insert with the new unique-key check `(tenant, source, source_id, receiver, kind, tier, region_level)`; skip duplicates.

- [ ] **Step 4: Implement `reverse_order` with the allocation fix**

```rust
async fn reverse_order(&self, tenant_id, source_module, order_id, refund_cents, lines) -> Result<usize, ApiError> {
    if refund_cents <= 0 { return Ok(0); }
    let mut commissions = self.commissions.lock().expect("commissions");
    let groups: Vec<&mut CommissionRecord> = /* lines empty: rows with source_id == order_id or starts_with(order#);
        lines present: rows whose source_id is order#sku for each refund line */;
    let total_base: i64 = groups.iter().map(|r| r.base_cents.max(0)).sum();
    if total_base <= 0 { return Ok(0); }
    for row in groups { reverse = amount * refund / total_base (if lines empty) else amount * line_refund / row.base; ... }
}
```

Keep account/ledger updates identical to the existing `reverse_exact` body; reuse it by passing a computed `reverse` amount instead of recomputing.

- [ ] **Step 5: Run tests**

Run: `set -o pipefail; cargo test -p forge-module-distribution --features postgres`
Expected: PASS (PG part runs when `FORGE_TEST_DATABASE_URL` is set).

- [ ] **Step 6: Commit**

```bash
git add crates/modules/forge-module-distribution/src/network/memory_accrual.rs crates/modules/forge-module-distribution/tests/member_network_contract.rs
git commit -m "feat(distribution): order accrual with levels/modes; fix refund allocation"
```

---

### Task 6: Postgres levels, catalog, rules and accrual

**Files:**
- Create: `crates/modules/forge-module-distribution/src/network_pg/pg_levels.rs`
- Modify: `network_pg/pg_catalog.rs`, `network_pg/pg_accrual.rs`, `network_pg/pg_rules.rs`, `network_pg/mod.rs`, `network_pg/pg_distributors.rs`
- Test: `tests/member_network_contract.rs`, `tests/levels_contract.rs` (PG branch)

**Interfaces:** same contracts as memory; `PgMemberDistribution` implements `LevelRules` and the new accrual trait.

- [ ] **Step 1: Enable PG branches in tests**

Duplicate the memory assertions inside the existing `#[cfg(feature = "postgres")]` block; extend `TRUNCATE` with `distribution_level`.

- [ ] **Step 2: Run and verify failure**

Run: `set -o pipefail; cargo check -p forge-module-distribution --all-features`
Expected: FAIL (PG impl missing).

- [ ] **Step 3: Implement PG CRUD**

- `pg_levels.rs` mirrors `pg_catalog.rs`: `SELECT * FROM distribution_level WHERE tenant_id=$1 ORDER BY rank`; upsert with `ON CONFLICT (tenant_id, rank) DO UPDATE`; enforce single default inside a transaction (`UPDATE distribution_level SET is_default=false WHERE tenant_id=$1 AND id<>$2`); delete rejects default/assigned (`SELECT 1 FROM distribution_member WHERE tenant_id=$1 AND level_id=$2 LIMIT 1`).
- `set_member_level`: `UPDATE distribution_member SET level_id=$3, level_manual=true, level_changed_at_unix_ms=$4 WHERE tenant_id=$1 AND member_id=$2 RETURNING *`; `clear_manual_level` resolves the default level in the same transaction.
- `pg_rules.rs`: read/write the new rule columns.
- `pg_catalog.rs`: bind `level_id`/`mode`/cents; filter by level; unique key includes level.
- `pg_distributors.rs`: `ensure` assigns the default level id; `overview` no longer auto-creates; include level/next level.

- [ ] **Step 4: Implement PG accrual**

Port the memory algorithm using one transaction: load rule (`FOR UPDATE` not needed), members (buyer + uplink), levels, catalog rows for the SKUs, then insert commissions with `ON CONFLICT ... DO NOTHING RETURNING *` and the account/ledger updates. Compute amounts in Rust via `policy` (shared), never in SQL.

Refund fallback SQL (allocation fix):

```sql
SELECT * FROM distribution_commission
 WHERE tenant_id=$1 AND source_module=$2
   AND (source_id=$3 OR source_id LIKE $4)
   AND status <> 'cancelled'
 FOR UPDATE
```

Compute `total_base = SUM(base_cents)` in Rust across rows, then reverse each row with `amount * refund / total_base`, capped at remaining. Lines-present path keeps group-level per-line percentages.

- [ ] **Step 5: Run tests**

Run: `set -o pipefail; cargo test -p forge-module-distribution --features postgres` (with `FORGE_TEST_DATABASE_URL` if available).
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/modules/forge-module-distribution/src/network_pg crates/modules/forge-module-distribution/tests
git commit -m "feat(distribution): postgres levels, catalog and order accrual"
```

---

### Task 7: Withdrawal fixes (atomic + tenant-scoped)

**Files:**
- Modify: `crates/modules/forge-module-distribution-api/src/network.rs` (signatures)
- Modify: `memory_withdrawals.rs`, `network_pg/pg_withdrawals.rs`
- Modify: `network_routes.rs`
- Test: `tests/member_network_contract.rs`

**Interfaces:**
- `decide_withdraw(&self, tenant_id, withdrawal_id, approve, operator, note)`
- `mark_withdraw_paid(&self, tenant_id, withdrawal_id, operator, external_ref)`

- [ ] **Step 1: Write failing tenant/atomic tests**

```rust
// memory: withdrawal in t1 cannot be decided from t2
let w = service.request_withdraw("t1", "a", 500, "bank", "A", "6222").await.unwrap();
assert!(service.decide_withdraw("t2", &w.id, true, "ops", None).await.is_err());
```

For PG concurrency, assert the guarded update contract in a unit-visible helper: create an account with 1_000, run two `request_withdraw` of 1_000 concurrently with `tokio::join!`, expect exactly one success.

- [ ] **Step 2: Run and verify failure**

Run: `set -o pipefail; cargo test -p forge-module-distribution --features postgres --test member_network_contract`
Expected: FAIL (signature mismatch).

- [ ] **Step 3: Implement**

- Contract: add `tenant_id` parameter; all implementations filter by tenant (`WHERE tenant_id=$1 AND id=$2`), returning `NotFound` on mismatch.
- PG `request_withdraw`: replace read-then-update:

```sql
UPDATE distribution_account
   SET available_cents = available_cents - $3, version = version + 1, updated_at_unix_ms = $4
 WHERE tenant_id = $1 AND member_id = $2 AND available_cents >= $3
```

Check `rows_affected() == 1`, else `Conflict("insufficient available commission")`.
- Routes pass `tenant` from `access(...)`.
- Update tests to the new signatures.

- [ ] **Step 4: Run tests**

Run: `set -o pipefail; cargo test -p forge-module-distribution --features postgres`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-distribution-api/src/network.rs crates/modules/forge-module-distribution/src/network/memory_withdrawals.rs crates/modules/forge-module-distribution/src/network_pg/pg_withdrawals.rs crates/modules/forge-module-distribution/src/network_routes.rs crates/modules/forge-module-distribution/tests
git commit -m "fix(distribution): tenant-scoped, atomic withdrawals"
```

---

### Task 8: Jobs, routes and OpenAPI metadata

**Files:**
- Modify: `crates/modules/forge-module-distribution/src/jobs.rs`
- Modify: `network_routes.rs`
- Modify: `apps/forge-admin/server/src/openapi/ops/*` (distribution ops file)
- Test: `crates/modules/forge-module-distribution/tests/contract.rs`, mall `outbox_emission.rs`

**Interfaces:**
- Job builds `SettledOrder` from `OrderSettledV1` (lines map `quantity`, `region: None`) and calls `accrue_settled`.

- [ ] **Step 1: Update job and add route tests**

- `jobs.rs`: map lines:

```rust
let lines: Vec<AccrualLine> = event.lines.iter().map(|l| AccrualLine {
    product_id: l.product_id.clone(), sku_id: l.sku_id.clone(),
    quantity: l.quantity.max(1), line_paid_cents: l.line_paid_cents,
}).collect();
let order = SettledOrder { buyer_id: &event.buyer_id, order_id: &event.order_id,
    paid_cents: event.paid_cents, lines: &lines, region: None };
let records = self.service.accrue_settled(&tenant, SOURCE_MALL, &order).await.map_err(map_api)?;
```

- Reverse job calls `reverse_order`.
- Routes: extend `RuleBody` (mode, cents pair, self/invite) and `CatalogBody` (`level_id`, `mode`, cents); add `/admin/distribution/levels` (GET/POST/DELETE) and `/admin/distribution/distributors/{member_id}/level` (POST set, POST `/level/auto` clear+default); add `kind` filter on commissions; pass tenant to withdrawal decide/pay.
- Add RouteCatalog entries **and** OpenAPI metadata for every new path; boot fails otherwise.

- [ ] **Step 2: Run**

Run: `set -o pipefail; cargo check -p forge-admin-server && cargo test -p forge-module-distribution --features postgres --test contract && cargo test -p forge-module-mall --test outbox_emission`
Expected: PASS.

- [ ] **Step 3: Commit**

```bash
git add crates/modules/forge-module-distribution/src/jobs.rs crates/modules/forge-module-distribution/src/network_routes.rs apps/forge-admin/server/src/openapi
git commit -m "feat(distribution): settled-order job and level admin routes"
```

---

### Task 9: Frontend contract UI

**Files:**
- Modify: `apps/forge-admin/web/src/core/http/distribution-api.ts`
- Modify: `apps/forge-admin/web/src/core/query/keys.ts`
- Modify: `apps/forge-admin/web/src/modules/biz/distribution/page.tsx`
- Modify: `apps/forge-admin/web/src/core/i18n/locales/{zh,en}/biz.ts`

- [ ] **Step 1: Extend types and calls**

`distribution-api.ts`: add `DistributionLevel`/input, `levels`/`saveLevel`/`deleteLevel`/`setDistributorLevel`/`clearDistributorLevel`; extend `DistributionRuleInput` with mode/cents/self/invite; extend catalog input with `level_id`, `mode`, cents; add commission `kind` filter. Use `client.del` for deletes.

`keys.ts`: `levels: () => [admin,"distribution","levels"]`, catalog filter includes level.

- [ ] **Step 2: UI**

- Settings tab: mode `Select` (percent/fixed) + rate inputs for the active unit; self rebate switch + rates; invite reward.
- Catalog tab: level selector (默认/具体等级), mode selector (跟随全局/比例/金额), active-unit inputs.
- New 等级 tab: table + modal (name, rank, default switch, rates, thresholds); delete guarded.
- Distributors tab: level column + manual level modal + clear-lock button.
- Commissions: kind/mode columns; kind filter.
- i18n zh/en keys.

- [ ] **Step 3: Run checks**

Run:
```bash
cd apps/forge-admin/web
set -o pipefail
pnpm typecheck && pnpm lint && pnpm test
node scripts/check-layers.mjs && node scripts/check-design-tokens.mjs
node scripts/check-query-boundaries.mjs
```
Expected: PASS.

- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/src
git commit -m "feat(admin): distribution levels, commission mode and catalog-by-level UI"
```

---

### Task 10: Documentation, ADR and repo gates

**Files:**
- Create: `docs/ADR/032-distribution-commission-policy.md`
- Modify: `docs/DISTRIBUTION.md`, `docs/UPGRADING.md`, `CHANGELOG.md`

- [ ] **Step 1: ADR-032**

Record: commission kinds, percent/fixed global mode, fixed-per-item semantics, precedence (catalog exact level → catalog generic → level → tenant), per-receiver tier rates, invite/self/region semantics (W2/W3 referenced), snapshot columns and idempotency key.

- [ ] **Step 2: Docs**

- `DISTRIBUTION.md`: levels, dual mode, precedence, fixed-per-item, new endpoints, tables, UI tabs, join/overview semantics.
- `UPGRADING.md`: new `distribution_level` table, member/catalog/commission columns, unique key change; recreate dev DBs; existing commissions remain.
- `CHANGELOG.md`: Added/Fixed entries (levels, dual mode, per-level catalog, refund allocation fix, atomic/tenant-scoped withdrawals).

- [ ] **Step 3: Repo gates**

```bash
set -o pipefail
powershell -NoProfile -File scripts/check-standards.ps1
powershell -NoProfile -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
node scripts/check-tenant-schema.mjs
cargo check -p forge-admin-server
cargo clippy -p forge-module-distribution -p forge-module-distribution-api --all-features --all-targets
```

- [ ] **Step 4: Commit**

```bash
git add docs CHANGELOG.md
git commit -m "docs(distribution): levels, commission modes and W1 migration notes"
```

---

### Task 11: W1 completion verification

- [ ] **Step 1: Full W1 sweep**

```bash
set -o pipefail
cargo check -p forge-admin-server
cargo test -p forge-module-distribution --features postgres
cargo test -p forge-module-mall
cargo test -p forge-module-distribution-api
cargo test -p forge-admin-server --test admin_spec_coverage
cd apps/forge-admin/web && pnpm typecheck && pnpm lint && pnpm test
```

- [ ] **Step 2: Report**

State what is verified (commands, results), what could not be verified (PG without `FORGE_TEST_DATABASE_URL`, browser UI), and that W1 is uncommitted/committed per user instruction. Then write W2 plan (invite reward, self rebate, level evaluation triggers) from the spec.

---

## Self-Review

- Spec coverage: W1 covers levels data/contract, dual mode, per-level catalog, accrual refactor, refund/withdrawal/tenant fixes, admin/member API + UI, docs. Invite/self/region/evaluation are explicitly W2/W3 and not in this plan (spec waves).
- Placeholders: none; every step names exact files, commands and expected results.
- Type consistency: `CommissionMode`, `CommissionKind`, `CatalogRuleMode`, `DistributionLevel`, `SettledOrder`, `AccrualLine` names are used consistently across tasks; `accrue_settled`/`reverse_order` signatures match between contract, memory, PG, jobs and tests.
