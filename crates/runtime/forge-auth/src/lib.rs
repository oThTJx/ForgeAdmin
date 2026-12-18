//! Auth capability (ADR-002 / ADR-007 / ADR-010 / ADR-013 / ADR-014 / ADR-016).
//! Optional — Kernel does not depend on this crate.
//!
//! - feature `web`: HTTP extractors
//! - feature `postgres`: PgUserDirectory / PgSessionStore
//! - feature `jobs`: [`DirectoryJobActorValidator`] bridge to forge-jobs
//! - password hashing: Argon2id by default ([`plaintext_hasher`] for tests only)

mod api_key;
mod cookie;
mod error;
mod gateway;
mod invitation;
mod impersonation;
mod login_attempts;
mod password;
mod service;
mod session;
mod totp;
mod user;
mod webauthn;

#[cfg(feature = "web")]
mod extract;

#[cfg(feature = "web")]
mod member;

#[cfg(feature = "web")]
mod middleware;

#[cfg(feature = "postgres")]
mod postgres;

#[cfg(feature = "jobs")]
mod job_actor;

#[cfg(feature = "redis")]
mod redis;

pub use api_key::{
    ApiKeyAuthenticator, ApiKeyError, ApiKeyMetadata, ApiKeyRecord, IssuedApiKey, RequestContext,
};
pub use impersonation::{
    ImpersonationError, ImpersonationGrant, IMPERSONATION_MAX_TTL_SECS,
};
pub use cookie::{
    clear_session_cookie, session_token_from_cookie_header, set_session_cookie, SESSION_COOKIE_NAME,
};
pub use error::{AuthError, AuthResult};
pub use gateway::{shared_auth, AuthFuture, AuthGateway, SharedAuth};
pub use invitation::{
    InvitationError, InvitationRecord, InvitationService, InvitationToken, IssuedInvitation,
};
pub use login_attempts::{
    attempt_key, LoginAttempt, LoginAttemptStore, MemoryLoginAttemptStore, HARD_FAILURES,
    HARD_LOCK_SECS, LOCK_SECS, MAX_FAILURES,
};
pub use password::{
    argon2_hasher, default_hasher, plaintext_hasher, validate_password, Argon2PasswordHasher,
    PasswordHasher, PlaintextPasswordHasher,
};
pub use service::{AuthService, DEFAULT_SESSION_TTL};
pub use session::{
    expiry_from_ttl, hash_session_token, infer_session_shell, new_session_id, unix_now,
    IdentityDomain, MemorySessionStore, SessionRecord, SessionScope, SessionStore, TenantBinding,
};
pub use totp::{
    AesGcmSecretCipher, SecretCipher, TotpAccount, TotpEnrollment, TotpError, TotpSecret,
    TotpVerifier, RECOVERY_CODE_COUNT,
};
pub use user::{
    MemoryUserDirectory, PrincipalState, SessionValidator, UserAccount, UserDirectory, UserStatus,
};
pub use webauthn::{
    AssertionFinish, RegistrationFinish, WebAuthnAssertion, WebAuthnAssertionRequest,
    WebAuthnCredential, WebAuthnError, WebAuthnRegistration, WebAuthnService,
    WebAuthnTestAuthenticator,
};

#[cfg(feature = "web")]
pub use extract::{
    evaluate_product_scope, has_permission, memory_auth, require_permission, BearerToken,
    CurrentUser, DefaultAuthService, ProductScopeDecision,
};

#[cfg(feature = "web")]
pub use member::{
    bearer_token_from_headers, member_session_required, tenant_product_from_headers,
    MemberAuthState, MemberPrincipal, MemberSessionRequiredLayer, MemberSessionRequiredService,
    MemberSessionResolver, TenantProductInstanceResolver, TENANT_PRODUCT_HEADER,
};

#[cfg(feature = "web")]
pub use middleware::{
    auth_session_optional, auth_session_required, control_write_denied_by_mfa,
    session_credential_from_headers, AuthSession, AuthSessionOptionalLayer,
    AuthSessionRequiredLayer, EffectivePermissions, EffectivePermissionsFuture,
    EffectivePermissionsResolver,
};

#[cfg(feature = "postgres")]
pub use login_attempts::{PgLoginAttemptStore, LOGIN_ATTEMPTS_SCHEMA_SQL};

#[cfg(feature = "postgres")]
pub use postgres::{PgSessionStore, PgUserDirectory, SCHEMA_SQL as PG_SCHEMA_SQL};

#[cfg(feature = "jobs")]
pub use job_actor::DirectoryJobActorValidator;

#[cfg(feature = "redis")]
pub use redis::{RedisLoginAttemptStore, RedisSessionStore};
