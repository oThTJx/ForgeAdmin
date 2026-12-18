//! Tenant product entitlement helpers (ADR-030 §4 / Plan B) plus the
//! entitlement snapshot model (W7-2).

use crate::app_catalog::AppCatalog;
use crate::product_catalog::ProductCatalog;
use crate::tenant::TenantScope;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Apps entitled for the effective tenant under the current deploy scope.
pub fn entitled_app_keys(
    products: &ProductCatalog,
    scope: &TenantScope,
    tenant_products: &[String],
    apps: &AppCatalog,
) -> BTreeSet<String> {
    products.entitled(tenant_products, scope, apps)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EntitlementStatus {
    #[default]
    Active,
    Trial,
    Suspended,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitlementSnapshot {
    pub tenant_product_id: String,
    pub features: BTreeSet<String>,
    pub quotas: BTreeMap<String, u64>,
    pub trial_ends_at_unix: Option<u64>,
    pub status: EntitlementStatus,
}

impl EntitlementSnapshot {
    /// Trial snapshots stop being active at `trial_ends_at_unix`; a suspended or
    /// expired snapshot is never active.
    pub fn is_active(&self, now_unix: u64) -> bool {
        match self.status {
            EntitlementStatus::Active => true,
            EntitlementStatus::Trial => {
                self.trial_ends_at_unix.is_none_or(|ends| now_unix < ends)
            }
            EntitlementStatus::Suspended | EntitlementStatus::Expired => false,
        }
    }

    pub fn supports(&self, feature: &str) -> bool {
        matches!(
            self.status,
            EntitlementStatus::Active | EntitlementStatus::Trial
        ) && self.features.contains(feature)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntitlementDiff {
    pub gained: BTreeSet<String>,
    pub lost: BTreeSet<String>,
    pub over_quota: Vec<String>,
}

/// Dry-run comparison of two snapshots for one instance.
pub fn diff(
    from: &EntitlementSnapshot,
    to: &EntitlementSnapshot,
    usage: &BTreeMap<String, u64>,
) -> EntitlementDiff {
    let gained = to.features.difference(&from.features).cloned().collect();
    let lost = from.features.difference(&to.features).cloned().collect();
    let mut over_quota: Vec<String> = to
        .quotas
        .iter()
        .filter(|(metric, limit)| usage.get(*metric).is_some_and(|used| *used > **limit))
        .map(|(metric, _)| metric.clone())
        .collect();
    over_quota.sort();
    EntitlementDiff {
        gained,
        lost,
        over_quota,
    }
}

/// Keep items whose feature the snapshot entitles.
pub fn project_by_feature<'a, T>(
    items: impl IntoIterator<Item = (&'a str, T)>,
    snapshot: &EntitlementSnapshot,
) -> Vec<T> {
    items
        .into_iter()
        .filter(|(feature, _)| snapshot.supports(feature))
        .map(|(_, item)| item)
        .collect()
}

pub trait EntitlementStore {
    fn snapshot(&self, tenant_product_id: &str) -> Option<EntitlementSnapshot>;
    fn save(&mut self, snapshot: EntitlementSnapshot);

    /// Dry-run the change for a known instance; `None` when the instance has no
    /// snapshot yet.
    fn diff(
        &self,
        tenant_product_id: &str,
        to: &EntitlementSnapshot,
        usage: &BTreeMap<String, u64>,
    ) -> Option<EntitlementDiff> {
        self.snapshot(tenant_product_id).map(|from| {
            diff(&from, to, usage)
        })
    }
}

#[derive(Debug, Default)]
pub struct MemoryEntitlementStore {
    rows: BTreeMap<String, EntitlementSnapshot>,
}

impl EntitlementStore for MemoryEntitlementStore {
    fn snapshot(&self, tenant_product_id: &str) -> Option<EntitlementSnapshot> {
        self.rows.get(tenant_product_id).cloned()
    }

    fn save(&mut self, snapshot: EntitlementSnapshot) {
        self.rows
            .insert(snapshot.tenant_product_id.clone(), snapshot);
    }
}

/// Product features may only reference features the host ships.
pub fn validate_product_features(
    host: &BTreeSet<String>,
    product: &BTreeSet<String>,
) -> Result<(), Vec<String>> {
    let unknown: Vec<String> = product.difference(host).cloned().collect();
    if unknown.is_empty() {
        Ok(())
    } else {
        Err(unknown)
    }
}

/// Menu projection rule.
///
/// `owner_id` is the owning module id. Menus owned by a **hosted** module are
/// kept only while the snapshot entitles that module (and is active); menus with
/// no owner, a platform-host owner, or a non-hosted (compiled-in) module stay.
pub fn project_menus<T: Clone>(
    menus: &[(T, Option<String>)],
    hosted_modules: &BTreeSet<String>,
    snapshot: &EntitlementSnapshot,
) -> Vec<T> {
    menus
        .iter()
        .filter(|(_, owner)| match owner {
            None => true,
            Some(owner_id) => {
                !hosted_modules.contains(owner_id) || snapshot.supports(owner_id)
            }
        })
        .map(|(menu, _)| menu.clone())
        .collect()
}
