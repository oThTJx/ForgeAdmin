//! Typed contribution descriptors declared by extensions before side effects.

use crate::manifest::ExtensionId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContributionKind {
    Route,
    OpenApi,
    Resource,
    AdminPage,
    Permission,
    Menu,
    RecordAction,
    BulkAction,
    PageAction,
    Migration,
    Job,
    Schedule,
    EventDeclaration,
    EventSubscription,
    HealthCheck,
    Cli,
    ConfigurationDefault,
}

impl ContributionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Route => "route",
            Self::OpenApi => "openapi",
            Self::Resource => "resource",
            Self::AdminPage => "admin_page",
            Self::Permission => "permission",
            Self::Menu => "menu",
            Self::RecordAction => "record_action",
            Self::BulkAction => "bulk_action",
            Self::PageAction => "page_action",
            Self::Migration => "migration",
            Self::Job => "job",
            Self::Schedule => "schedule",
            Self::EventDeclaration => "event_declaration",
            Self::EventSubscription => "event_subscription",
            Self::HealthCheck => "health_check",
            Self::Cli => "cli",
            Self::ConfigurationDefault => "configuration_default",
        }
    }

    /// Stable capability name required to emit this contribution kind.
    pub fn required_capability(&self) -> &'static str {
        match self {
            Self::Route => "route",
            Self::OpenApi => "openapi",
            Self::Resource => "resource",
            Self::AdminPage => "admin_page",
            Self::Permission => "permission",
            Self::Menu => "menu",
            Self::RecordAction => "record_action",
            Self::BulkAction => "bulk_action",
            Self::PageAction => "page_action",
            Self::Migration => "migration",
            Self::Job => "job",
            Self::Schedule => "schedule",
            Self::EventDeclaration => "event",
            Self::EventSubscription => "event",
            Self::HealthCheck => "health",
            Self::Cli => "cli",
            Self::ConfigurationDefault => "configuration",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributionDescriptor {
    pub owner: ExtensionId,
    pub kind: ContributionKind,
    pub key: String,
    pub schema_version: u32,
}

impl ContributionDescriptor {
    pub fn new(owner: ExtensionId, kind: ContributionKind, key: impl Into<String>) -> Self {
        Self {
            owner,
            kind,
            key: key.into(),
            schema_version: 1,
        }
    }

    fn placeholder_owner() -> ExtensionId {
        ExtensionId::new("forge.extension.placeholder").expect("placeholder")
    }

    pub fn route(method: &str, path: &str) -> Self {
        Self::new(
            Self::placeholder_owner(),
            ContributionKind::Route,
            format!("{} {}", method.to_uppercase(), normalize_route_path(path)),
        )
    }

    pub fn resource(id: &str) -> Self {
        Self::new(
            Self::placeholder_owner(),
            ContributionKind::Resource,
            id.to_string(),
        )
    }

    pub fn menu(id: &str) -> Self {
        Self::new(
            Self::placeholder_owner(),
            ContributionKind::Menu,
            id.to_string(),
        )
    }

    pub fn permission(code: &str) -> Self {
        Self::new(
            Self::placeholder_owner(),
            ContributionKind::Permission,
            code.to_string(),
        )
    }

    pub fn openapi(operation_id: &str) -> Self {
        Self::new(
            Self::placeholder_owner(),
            ContributionKind::OpenApi,
            operation_id.to_string(),
        )
    }

    pub fn migration(extension_id: &str, version: i64) -> Self {
        Self::new(
            Self::placeholder_owner(),
            ContributionKind::Migration,
            format!("{extension_id}:{version}"),
        )
    }

    pub fn with_owner(mut self, owner: ExtensionId) -> Self {
        self.owner = owner;
        self
    }

    pub fn owned(extension_id: &str, kind: ContributionKind, key: impl Into<String>) -> Self {
        let owner = ExtensionId::new(extension_id).expect("valid extension id");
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
