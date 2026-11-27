//! Auth capability (ADR-002 / ADR-007 / ADR-010 / ADR-013 / ADR-014 / ADR-016).
//! Optional — Kernel does not depend on this crate.
//!
//! - feature `web`: HTTP extractors
//! - feature `postgres`: PgUserDirectory / PgSessionStore
//! - feature `argon2`: Argon2id password hasher

mod error;
mod gateway;
mod password;
mod service;
mod session;
mod user;

#[cfg(feature = "web")]
mod extract;

#[cfg(feature = "web")]
mod middleware;

#[cfg(feature = "postgres")]
mod postgres;

pub use error::{AuthError, AuthResult};
pub use gateway::{shared_auth, AuthFuture, AuthGateway, SharedAuth};
pub use password::{default_hasher, plaintext_hasher, PasswordHasher, PlaintextPasswordHasher};
pub use service::{AuthService, DEFAULT_SESSION_TTL};
pub use session::{
    expiry_from_ttl, new_session_id, unix_now, MemorySessionStore, SessionRecord, SessionStore,
};
pub use user::{MemoryUserDirectory, UserAccount, UserDirectory, UserStatus};

#[cfg(feature = "argon2")]
pub use password::{argon2_hasher, Argon2PasswordHasher};

#[cfg(feature = "web")]
pub use extract::{memory_auth, BearerToken, CurrentUser, DefaultAuthService};

#[cfg(feature = "web")]
pub use middleware::{
    auth_session_optional, auth_session_required, AuthSession, AuthSessionMiddleware,
};

#[cfg(feature = "postgres")]
pub use postgres::{PgSessionStore, PgUserDirectory};
