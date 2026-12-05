//! Typed hook sets for pure Module extension points.
//!
//! # Purity rule
//!
//! Hook trait methods must be **pure policy**: no database access, no network IO,
//! no clocks, and no ambient process state. A hook receives only the values in its
//! signature (plus `&self`) and returns a decision or adjustment.
//!
//! # Escape hatch
//!
//! Work that needs IO belongs in an **event consumer** or a normal Module
//! dependency (`-api` call with [`crate::core::ModuleContext`]), not in a hook.
//! Providers expose hook traits; consumers contribute implementations via
//! [`super::ModuleRegistrar::add_hook`].

/// Ordered set of hook implementations of the same type.
#[derive(Debug, Clone)]
pub struct HookSet<T> {
    pub items: Vec<T>,
}

impl<T> Default for HookSet<T> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<T> HookSet<T> {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn new(item: T) -> Self {
        Self { items: vec![item] }
    }

    pub fn merge(&mut self, other: Self) {
        self.items.extend(other.items);
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}
