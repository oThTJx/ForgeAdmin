//! Fixed typed Module contribution aggregate.
//!
//! The Kernel owns lifecycle only. Product Modules return this concrete value;
//! the Profile host merges its fields directly without `TypeId` lookup.

mod contributions;

pub use contributions::{ContributedModule, ModuleContributions};
