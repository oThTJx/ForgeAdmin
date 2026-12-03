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

/// Optional migration fragment registration (profile process still owns the linear ledger).
#[derive(Debug, Default, Clone)]
pub struct MigrationContribution {
    pub owners: Vec<String>,
}

impl MigrationContribution {
    pub fn merge(&mut self, other: Self) {
        self.owners.extend(other.owners);
    }
}

/// Optional job definition ids contributed by modules (host still owns the registry wiring).
#[derive(Debug, Default, Clone)]
pub struct JobContribution {
    pub job_names: Vec<String>,
}

impl JobContribution {
    pub fn merge(&mut self, other: Self) {
        self.job_names.extend(other.job_names);
    }
}
