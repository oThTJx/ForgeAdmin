//! Module contribution slots for Admin hosts (ADR-021).

use crate::{AdminResourceSpec, MenuSeed};
use forge_contracts::admin::UiSlotSpec;

#[derive(Debug, Default, Clone)]
pub struct MenuContribution {
    pub seeds: Vec<MenuSeed>,
}

impl MenuContribution {
    pub fn from_seeds(seeds: Vec<MenuSeed>) -> Self {
        Self { seeds }
    }

    pub fn merge(&mut self, other: Self) {
        self.seeds.extend(other.seeds);
    }
}

#[derive(Debug, Default, Clone)]
pub struct PermissionContribution {
    pub codes: Vec<String>,
}

impl PermissionContribution {
    pub fn from_codes<I, S>(codes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            codes: codes.into_iter().map(Into::into).collect(),
        }
    }

    pub fn merge(&mut self, other: Self) {
        self.codes.extend(other.codes);
    }
}

#[derive(Debug, Default, Clone)]
pub struct AdminResourceContribution {
    pub resources: Vec<AdminResourceSpec>,
}

impl AdminResourceContribution {
    pub fn from_resources(resources: Vec<AdminResourceSpec>) -> Self {
        Self { resources }
    }

    pub fn merge(&mut self, other: Self) {
        self.resources.extend(other.resources);
    }
}

/// CRUD data providers keyed by resource id (paired with [`AdminResourceContribution`]).
#[derive(Default, Clone)]
pub struct ResourceProviderContribution {
    pub providers:
        std::collections::HashMap<String, std::sync::Arc<dyn crate::ResourceDataProvider>>,
}

impl ResourceProviderContribution {
    pub fn single(
        resource_id: impl Into<String>,
        provider: std::sync::Arc<dyn crate::ResourceDataProvider>,
    ) -> Self {
        let mut providers = std::collections::HashMap::new();
        providers.insert(resource_id.into(), provider);
        Self { providers }
    }

    pub fn from_map(
        providers: std::collections::HashMap<
            String,
            std::sync::Arc<dyn crate::ResourceDataProvider>,
        >,
    ) -> Self {
        Self { providers }
    }

    pub fn merge(&mut self, other: Self) {
        self.providers.extend(other.providers);
    }
}

/// One SQL fragment a Module registers into the namespaced ledger.
///
/// Ledger key is `(module_id, local_version)`. Host rows use `forge.host`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationFragment {
    pub module_id: String,
    pub local_version: i64,
    pub name: String,
    pub up_sql: String,
    /// False for statements that cannot run inside a transaction.
    pub transactional: bool,
}

impl MigrationFragment {
    /// Build a fragment; `module_id` is stamped by [`MigrationContribution::from_fragments`].
    pub fn new(local_version: i64, name: impl Into<String>, up_sql: impl Into<String>) -> Self {
        Self {
            module_id: String::new(),
            local_version,
            name: name.into(),
            up_sql: up_sql.into(),
            transactional: true,
        }
    }

    /// Non-transactional fragment (`CREATE INDEX CONCURRENTLY`, ...).
    pub fn non_transactional(
        local_version: i64,
        name: impl Into<String>,
        up_sql: impl Into<String>,
    ) -> Self {
        Self {
            transactional: false,
            ..Self::new(local_version, name, up_sql)
        }
    }

    pub fn into_migration(self) -> forge_data::Migration {
        let mut migration = forge_data::Migration::new(self.local_version, self.name, self.up_sql);
        migration.transactional = self.transactional;
        migration
    }
}

/// Module-owned migration fragments + owner ids (profile process owns the linear ledger).
#[derive(Debug, Default, Clone)]
pub struct MigrationContribution {
    pub owners: Vec<String>,
    pub fragments: Vec<MigrationFragment>,
}

impl MigrationContribution {
    pub fn owner(module_id: impl Into<String>) -> Self {
        Self {
            owners: vec![module_id.into()],
            fragments: Vec::new(),
        }
    }

    pub fn from_fragments(
        module_id: impl Into<String>,
        mut fragments: Vec<MigrationFragment>,
    ) -> Self {
        let id = module_id.into();
        for fragment in &mut fragments {
            if fragment.module_id.trim().is_empty() {
                fragment.module_id = id.clone();
            }
        }
        Self {
            owners: vec![id],
            fragments,
        }
    }

    pub fn merge(&mut self, other: Self) {
        self.owners.extend(other.owners);
        self.fragments.extend(other.fragments);
    }
}

/// UI slot mounts contributed by Modules (additive Admin schema projection).
#[derive(Debug, Default, Clone)]
pub struct UiSlotContribution {
    pub slots: Vec<UiSlotSpec>,
}

impl UiSlotContribution {
    pub fn from_slots(slots: Vec<UiSlotSpec>) -> Self {
        Self { slots }
    }

    pub fn single(slot: UiSlotSpec) -> Self {
        Self { slots: vec![slot] }
    }

    pub fn merge(&mut self, other: Self) {
        self.slots.extend(other.slots);
    }
}
