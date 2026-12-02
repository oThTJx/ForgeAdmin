use serde::{Deserialize, Serialize};

use super::field::LocalizedText;
use super::validation::{AdminSpecError, AdminSpecResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    Record,
    Bulk,
    Page,
}

/// Selection rule for record/bulk actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionSelection {
    None,
    Single,
    Multiple,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionSpec {
    pub name: String,
    pub kind: ActionKind,
    #[serde(default)]
    pub permission: Option<String>,
    pub selection: ActionSelection,
    #[serde(default)]
    pub input_schema: Option<serde_json::Value>,
    #[serde(default)]
    pub output_schema: Option<serde_json::Value>,
    pub confirm: bool,
    pub require_audit: bool,
    pub require_idempotency: bool,
    pub transactional: bool,
    /// When false, never listed in Admin metadata (still executable if mounted).
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub labels: Option<LocalizedText>,
}

fn default_true() -> bool {
    true
}

impl ActionSpec {
    pub fn record(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: ActionKind::Record,
            permission: None,
            selection: ActionSelection::Single,
            input_schema: None,
            output_schema: None,
            confirm: false,
            require_audit: true,
            require_idempotency: false,
            transactional: true,
            visible: true,
            labels: None,
        }
    }

    pub fn bulk(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: ActionKind::Bulk,
            permission: None,
            selection: ActionSelection::Multiple,
            input_schema: None,
            output_schema: None,
            confirm: true,
            require_audit: true,
            require_idempotency: false,
            transactional: true,
            visible: true,
            labels: None,
        }
    }

    pub fn page(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: ActionKind::Page,
            permission: None,
            selection: ActionSelection::None,
            input_schema: None,
            output_schema: None,
            confirm: false,
            require_audit: false,
            require_idempotency: false,
            transactional: false,
            visible: true,
            labels: None,
        }
    }

    pub fn permission(mut self, code: impl Into<String>) -> Self {
        self.permission = Some(code.into());
        self
    }

    pub fn require_idempotency(mut self) -> Self {
        self.require_idempotency = true;
        self
    }

    pub fn require_audit(mut self) -> Self {
        self.require_audit = true;
        self
    }

    pub fn transactional(mut self, yes: bool) -> Self {
        self.transactional = yes;
        self
    }

    pub fn visible(mut self, yes: bool) -> Self {
        self.visible = yes;
        self
    }

    pub fn validate(&self) -> AdminSpecResult<()> {
        if self.name.is_empty() {
            return Err(AdminSpecError::InvalidActionName(self.name.clone()));
        }
        if self
            .permission
            .as_ref()
            .map(|p| p.is_empty())
            .unwrap_or(true)
        {
            return Err(AdminSpecError::MissingActionPermission(self.name.clone()));
        }
        match (self.kind, self.selection) {
            (ActionKind::Record, ActionSelection::Single) => {}
            (ActionKind::Bulk, ActionSelection::Multiple) => {}
            (ActionKind::Page, ActionSelection::None) => {}
            _ => {
                return Err(AdminSpecError::InvalidActionSelection(self.name.clone()));
            }
        }
        Ok(())
    }
}
