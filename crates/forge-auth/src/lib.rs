//! Auth capability (ADR-002 / ADR-007 / ADR-010). Optional — Kernel does not depend on this crate.

mod error;
mod extract;
mod service;
mod session;
mod user;

pub use error::{AuthError, AuthResult};
pub use extract::{memory_auth, BearerToken, CurrentUser, DefaultAuthService};
pub use service::AuthService;
pub use session::{MemorySessionStore, SessionRecord, SessionStore};
pub use user::{MemoryUserDirectory, UserAccount, UserDirectory, UserStatus};
