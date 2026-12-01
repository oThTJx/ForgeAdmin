//! Typed contribution descriptors declared by plugins before side effects.

use crate::manifest::PluginId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContributionKind {
    Route,
    Resource,
    Permission,
    Menu,
    Migration,
    Job,
    Event,
    HealthCheck,
    OpenApi,
    Cli,
}

impl ContributionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Route => "route",
            Self::Resource => "resource",
            Self::Permission => "permission",
            Self::Menu => "menu",
            Self::Migration => "migration",
            Self::Job => "job",
            Self::Event => "event",
            Self::HealthCheck => "health",
            Self::OpenApi => "openapi",
            Self::Cli => "cli",
        }
    }

    pub fn from_capability(cap: &str) -> Option<Self> {
        match cap {
            "route" | "routes" => Some(Self::Route),
            "resource" | "resources" => Some(Self::Resource),
            "permission" | "permissions" => Some(Self::Permission),
            "menu" | "menus" => Some(Self::Menu),
            "migration" | "migrations" => Some(Self::Migration),
            "job" | "jobs" => Some(Self::Job),
            "event" | "events" => Some(Self::Event),
            "health" | "health_check" | "health_checks" => Some(Self::HealthCheck),
            "openapi" => Some(Self::OpenApi),
            "cli" => Some(Self::Cli),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributionDescriptor {
    pub owner: PluginId,
    pub kind: ContributionKind,
    pub key: String,
    pub schema_version: u32,
}

impl ContributionDescriptor {
    pub fn new(owner: PluginId, kind: ContributionKind, key: impl Into<String>) -> Self {
        Self {
            owner,
            kind,
            key: key.into(),
            schema_version: 1,
        }
    }

    pub fn route(method: &str, path: &str) -> Self {
        let owner = PluginId::new("forge.plugin.placeholder").expect("placeholder");
        Self::new(
            owner,
            ContributionKind::Route,
            format!("{} {}", method.to_uppercase(), normalize_route_path(path)),
        )
    }

    pub fn resource(id: &str) -> Self {
        let owner = PluginId::new("forge.plugin.placeholder").expect("placeholder");
        Self::new(owner, ContributionKind::Resource, id.to_string())
    }

    pub fn menu(id: &str) -> Self {
        let owner = PluginId::new("forge.plugin.placeholder").expect("placeholder");
        Self::new(owner, ContributionKind::Menu, id.to_string())
    }

    pub fn permission(code: &str) -> Self {
        let owner = PluginId::new("forge.plugin.placeholder").expect("placeholder");
        Self::new(owner, ContributionKind::Permission, code.to_string())
    }

    pub fn openapi(operation_id: &str) -> Self {
        let owner = PluginId::new("forge.plugin.placeholder").expect("placeholder");
        Self::new(owner, ContributionKind::OpenApi, operation_id.to_string())
    }

    pub fn migration(plugin_id: &str, version: i64) -> Self {
        let owner = PluginId::new("forge.plugin.placeholder").expect("placeholder");
        Self::new(
            owner,
            ContributionKind::Migration,
            format!("{plugin_id}:{version}"),
        )
    }

    pub fn with_owner(mut self, owner: PluginId) -> Self {
        self.owner = owner;
        self
    }

    pub fn owned(plugin_id: &str, kind: ContributionKind, key: impl Into<String>) -> Self {
        let owner = PluginId::new(plugin_id).expect("valid plugin id");
        Self::new(owner, kind, key)
    }

    pub fn conflict_key(&self) -> String {
        format!("{}:{}", self.kind.as_str(), self.key)
    }
}

/// Normalize `/users/{id}` and `/users/{uid}` to `/users/{}` for conflict detection.
pub fn normalize_route_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut chars = path.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            while let Some(n) = chars.next() {
                if n == '}' {
                    break;
                }
            }
            out.push('{');
            out.push('}');
        } else {
            out.push(c);
        }
    }
    out
}
