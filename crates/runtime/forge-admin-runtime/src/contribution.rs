//! Module contribution slots for Admin hosts (ADR-021).

use crate::{AdminResourceSpec, MenuSeed};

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

/// One SQL fragment a Module registers into the profile-owned linear ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationFragment {
    pub version: i64,
    pub name: String,
    pub up_sql: String,
}

impl MigrationFragment {
    pub fn new(version: i64, name: impl Into<String>, up_sql: impl Into<String>) -> Self {
        Self {
            version,
            name: name.into(),
            up_sql: up_sql.into(),
        }
    }

    pub fn into_migration(self) -> forge_data::Migration {
        forge_data::Migration::new(self.version, self.name, self.up_sql)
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

    pub fn from_fragments(module_id: impl Into<String>, fragments: Vec<MigrationFragment>) -> Self {
        Self {
            owners: vec![module_id.into()],
            fragments,
        }
    }

    pub fn merge(&mut self, other: Self) {
        self.owners.extend(other.owners);
        self.fragments.extend(other.fragments);
    }
}
