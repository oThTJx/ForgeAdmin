//! Principal context for multi-entry apps (ADR-010).
//!
//! Framework provides **entry** + open **attributes**.
//! Business dimensions (tenant, store, …) are application keys — not Kernel types.

use std::collections::BTreeMap;

/// Logical product / API entry (port). Application-defined names.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntryId(pub String);

impl EntryId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for EntryId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for EntryId {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

/// Open attribute bag on the principal (scope claims, labels, …).
///
/// Example app keys: `"tenant"`, `"store"`, `"region"` — chosen by the app, not the framework.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AttrMap {
    inner: BTreeMap<String, String>,
}

impl AttrMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.inner.insert(key.into(), value.into());
        self
    }

    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.inner.insert(key.into(), value.into());
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.inner.get(key).map(String::as_str)
    }

    pub fn remove(&mut self, key: &str) -> Option<String> {
        self.inner.remove(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.inner.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
}
