//! Independent DI spike for the framework kernel.
//!
//! Design basis: `research/architecture` (ADR-000/003, KERNEL-MVP).
//! Not a port of Laravel Container, FastAPI Depends, or Loco SharedStore.

mod container;
mod error;
mod graph;
mod holder;
mod key;
mod lifetime;
mod scope;

pub use container::{Container, ContainerBuilder};
pub use error::{DiError, DiResult};
pub use key::{Qualifier, ServiceHandle, ServiceKey};
pub use lifetime::ServiceLifetime;
pub use scope::Scope;
