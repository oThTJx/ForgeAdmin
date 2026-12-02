//! Isolated remote extension protocol (Plan 06 Task 3).
//!
//! Wire schema: `proto/forge/extension/v1/extension.proto`.
//! Remote extensions never receive a PostgreSQL URL or `PgPool` handle.

mod capability;
mod client;
mod fake_server;
mod protocol;

pub use capability::{
    now_unix_ms, AuthMode, CapabilityError, CapabilityToken,
};
pub use client::{RemoteClientError, RemoteExtensionClient};
pub use fake_server::{
    checksum_manifest, remote_manifest, sign_manifest, verify_manifest_signature,
    FakeRemoteError, FakeRemoteExtension,
};
pub use protocol::{
    CapabilityGrantRequest, CapabilityGrantResponse, DrainRequest, DrainResponse,
    HandshakeRequest, HandshakeResponse, HealthRequest, ManifestExchangeRequest,
    ManifestExchangeResponse, RemoteContributionRequest, RemoteContributionResponse,
    RemoteHealth,
};
