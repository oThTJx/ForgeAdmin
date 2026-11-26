//! Application lifecycle without knowing Module / Web / Agent types (ADR-001/003).

mod error;
mod journal;
mod shutdown;
mod state;

pub use error::{LifecycleError, LifecycleResult};
pub use journal::{ResourceJournal, ResourceName};
pub use shutdown::{ShutdownCoordinator, ShutdownReport};
pub use state::ApplicationState;
