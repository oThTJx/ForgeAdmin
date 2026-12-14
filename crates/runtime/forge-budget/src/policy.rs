//! Budget policy identity, scopes, validation, and catalog resolution.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Default alert pressure points: 50%, 80%, 100% of the window limit.
pub const DEFAULT_ALERT_THRESHOLDS_BPS: [u32; 3] = [5_000, 8_000, 10_000];

fn default_thresholds() -> Vec<u32> {
    DEFAULT_ALERT_THRESHOLDS_BPS.to_vec()
}

fn default_hard_stop() -> bool {
    true
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

/// Reset cadence for a budget ledger window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetWindow {
    #[default]
    Day,
    Month,
}

impl BudgetWindow {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Month => "month",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "day" => Some(Self::Day),
            "month" => Some(Self::Month),
            _ => None,
        }
    }
}

/// Active policies are enforced; disabled policies are kept for history only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetState {
    #[default]
    Active,
    Disabled,
}

impl BudgetState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "active" => Some(Self::Active),
            "disabled" => Some(Self::Disabled),
            _ => None,
        }
    }
}

/// Where a policy applies. Specificity increases from platform to route.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BudgetScope {
    /// `None` = all tenants (platform or global route scope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    /// `None` = every route in the scope (tenant/platform-wide).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BudgetScopeKind {
    Platform,
    Tenant,
    Route,
}

impl BudgetScope {
    pub const fn kind(&self) -> BudgetScopeKind {
        if self.route.is_some() {
            BudgetScopeKind::Route
        } else if self.tenant_id.is_some() {
            BudgetScopeKind::Tenant
        } else {
            BudgetScopeKind::Platform
        }
    }

    /// A request is governed by every scope that contains it (all must pass).
    pub fn matches(&self, tenant_id: Option<&str>, route: &str) -> bool {
        match self.kind() {
            BudgetScopeKind::Platform => true,
            BudgetScopeKind::Tenant => {
                tenant_id.is_some() && self.tenant_id.as_deref() == tenant_id
            }
            BudgetScopeKind::Route => {
                self.route.as_deref() == Some(route)
                    && (self.tenant_id.is_none() || self.tenant_id.as_deref() == tenant_id)
            }
        }
    }

    pub fn validate(&self) -> Result<(), BudgetPolicyError> {
        if self
            .tenant_id
            .as_deref()
            .is_some_and(|v| v.trim().is_empty())
        {
            return Err(BudgetPolicyError::invalid(
                "tenant_id",
                "tenant scope id must not be empty",
            ));
        }
        if self.route.as_deref().is_some_and(|v| v.trim().is_empty()) {
            return Err(BudgetPolicyError::invalid(
                "route",
                "route scope id must not be empty",
            ));
        }
        Ok(())
    }
}

/// Durable budget policy. `id` is the stable handle routes and ledgers use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetPolicyRecord {
    pub id: String,
    #[serde(default)]
    pub version: u64,
    #[serde(default)]
    pub name: String,
    #[serde(flatten)]
    pub scope: BudgetScope,
    #[serde(default)]
    pub budget_window: BudgetWindow,
    /// Window ceiling in micros (1e-6 currency units).
    pub limit_micros: u64,
    /// Hard stop denies admission at the ceiling; soft stop only records/alerts.
    #[serde(default = "default_hard_stop")]
    pub hard_stop: bool,
    /// Ascending basis points in `1..=10_000`, e.g. `5000` = 50%.
    #[serde(default = "default_thresholds")]
    pub alert_thresholds_bps: Vec<u32>,
    #[serde(default)]
    pub status: BudgetState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub created_at_unix_ms: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at_unix_ms: u64,
}

impl BudgetPolicyRecord {
    pub fn validate(&self) -> Result<(), BudgetPolicyError> {
        validate_policy(self)
    }

    pub fn is_active(&self) -> bool {
        self.status == BudgetState::Active
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BudgetPolicyError {
    #[error("{field}: {message}")]
    Invalid {
        field: &'static str,
        message: String,
    },
    #[error("duplicate budget scope: `{0}` and `{1}` share the same scope and window")]
    DuplicateScope(String, String),
    #[error("duplicate budget name `{0}`")]
    DuplicateName(String),
}

impl BudgetPolicyError {
    pub fn invalid(field: &'static str, message: impl Into<String>) -> Self {
        Self::Invalid {
            field,
            message: message.into(),
        }
    }

    pub fn field(&self) -> Option<&'static str> {
        match self {
            Self::Invalid { field, .. } => Some(field),
            _ => None,
        }
    }
}

pub fn validate_thresholds_bps(thresholds: &[u32]) -> Result<(), BudgetPolicyError> {
    if thresholds.is_empty() {
        return Err(BudgetPolicyError::invalid(
            "alert_thresholds_bps",
            "at least one alert threshold is required",
        ));
    }
    let mut prior = 0;
    for threshold in thresholds {
        if *threshold == 0 || *threshold > 10_000 {
            return Err(BudgetPolicyError::invalid(
                "alert_thresholds_bps",
                "thresholds must be in (0, 10000] basis points",
            ));
        }
        if *threshold <= prior {
            return Err(BudgetPolicyError::invalid(
                "alert_thresholds_bps",
                "thresholds must be strictly ascending",
            ));
        }
        prior = *threshold;
    }
    Ok(())
}

pub fn validate_policy(policy: &BudgetPolicyRecord) -> Result<(), BudgetPolicyError> {
    let id = policy.id.trim();
    if id.is_empty() {
        return Err(BudgetPolicyError::invalid(
            "id",
            "budget id must not be empty",
        ));
    }
    if id.len() > 128 {
        return Err(BudgetPolicyError::invalid("id", "budget id is too long"));
    }
    if policy.name.trim().is_empty() {
        return Err(BudgetPolicyError::invalid(
            "name",
            "budget name must not be empty",
        ));
    }
    if policy.name.len() > 160 {
        return Err(BudgetPolicyError::invalid(
            "name",
            "budget name is too long",
        ));
    }
    if policy.limit_micros == 0 {
        return Err(BudgetPolicyError::invalid(
            "limit_micros",
            "budget limit must be positive",
        ));
    }
    policy.scope.validate()?;
    validate_thresholds_bps(&policy.alert_thresholds_bps)?;
    Ok(())
}

/// Control-plane catalog keyed by policy id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetPolicyCatalog {
    pub by_id: BTreeMap<String, BudgetPolicyRecord>,
}

impl BudgetPolicyCatalog {
    /// All active policies containing `(tenant, route)`, narrowest first.
    ///
    /// Every returned policy is an independent cap; a request must pass all.
    pub fn applicable(&self, tenant_id: Option<&str>, route: &str) -> Vec<BudgetPolicyRecord> {
        let mut rows: Vec<&BudgetPolicyRecord> = self
            .by_id
            .values()
            .filter(|policy| policy.is_active() && policy.scope.matches(tenant_id, route))
            .collect();
        rows.sort_by(|left, right| {
            scope_specificity(right)
                .cmp(&scope_specificity(left))
                .then_with(|| left.id.cmp(&right.id))
        });
        rows.into_iter().cloned().collect()
    }

    /// Reject catalogs that would make enforcement ambiguous or unauditable.
    pub fn validate(&self) -> Result<(), BudgetPolicyError> {
        let mut scopes: BTreeMap<(String, String, &'static str), &str> = BTreeMap::new();
        let mut names: BTreeMap<&str, &str> = BTreeMap::new();
        for policy in self.by_id.values() {
            policy.validate()?;
            let key = (
                policy.scope.tenant_id.clone().unwrap_or_default(),
                policy.scope.route.clone().unwrap_or_default(),
                policy.budget_window.as_str(),
            );
            if let Some(prior) = scopes.insert(key, policy.id.as_str()) {
                return Err(BudgetPolicyError::DuplicateScope(
                    prior.to_string(),
                    policy.id.clone(),
                ));
            }
            if let Some(prior) = names.insert(policy.name.trim(), policy.id.as_str()) {
                return Err(BudgetPolicyError::DuplicateName(format!(
                    "{prior} / {}",
                    policy.id
                )));
            }
        }
        Ok(())
    }
}

fn scope_specificity(policy: &BudgetPolicyRecord) -> (u8, u8) {
    let kind = match policy.scope.kind() {
        BudgetScopeKind::Route => 2,
        BudgetScopeKind::Tenant => 1,
        BudgetScopeKind::Platform => 0,
    };
    let tenant = u8::from(policy.scope.tenant_id.is_some());
    (kind, tenant)
}
