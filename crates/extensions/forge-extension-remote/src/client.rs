//! Host-side remote extension client.

use crate::capability::{now_unix_ms, AuthMode, CapabilityToken};
use crate::fake_server::{
    checksum_manifest, verify_manifest_signature, FakeRemoteError, FakeRemoteExtension,
};
use crate::protocol::*;
use forge_extension_api::ExtensionManifest;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum RemoteClientError {
    #[error(transparent)]
    Remote(#[from] FakeRemoteError),
    #[error("manifest checksum mismatch")]
    ChecksumMismatch,
    #[error("manifest signature invalid")]
    BadManifestSignature,
    #[error("invalid manifest json")]
    InvalidManifest,
    #[error("deadline exceeded")]
    DeadlineExceeded,
    #[error("cancelled")]
    Cancelled,
    #[error("not connected")]
    NotConnected,
}

/// Host client for an isolated remote extension.
pub struct RemoteExtensionClient {
    remote: Arc<FakeRemoteExtension>,
    auth_mode: AuthMode,
    allow_unsigned: bool,
    request_timeout: Duration,
    manifest_signing_key: Vec<u8>,
    session_id: Option<String>,
    capability_token: Option<String>,
    expected_checksum: Option<String>,
}

impl RemoteExtensionClient {
    pub fn connect(remote: Arc<FakeRemoteExtension>) -> Self {
        Self {
            auth_mode: AuthMode::SignedToken,
            allow_unsigned: remote.allow_unsigned,
            request_timeout: Duration::from_secs(5),
            manifest_signing_key: remote.manifest_signing_key.clone(),
            remote,
            session_id: None,
            capability_token: None,
            expected_checksum: None,
        }
    }

    pub fn with_auth(mut self, mode: AuthMode) -> Self {
        self.auth_mode = mode;
        self
    }

    pub fn with_allow_unsigned(mut self, yes: bool) -> Self {
        self.allow_unsigned = yes;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = timeout;
        self
    }

    pub fn with_expected_checksum(mut self, checksum: impl Into<String>) -> Self {
        self.expected_checksum = Some(checksum.into());
        self
    }

    pub async fn handshake(
        &mut self,
        platform_api_version: &str,
    ) -> Result<HandshakeResponse, RemoteClientError> {
        if self.auth_mode == AuthMode::UnsignedDev && !self.allow_unsigned {
            return Err(FakeRemoteError::Capability(
                crate::capability::CapabilityError::UnsignedForbidden,
            )
            .into());
        }
        let req = HandshakeRequest {
            platform_api_version: platform_api_version.into(),
            auth_mode: self.auth_mode.as_str().into(),
            client_nonce: Uuid::new_v4().to_string(),
            trace_parent: Some("00-trace".into()),
        };
        let resp = self.with_deadline(self.remote.handshake(req)).await?;
        self.session_id = Some(resp.session_id.clone());
        Ok(resp)
    }

    pub async fn exchange_manifest(&self) -> Result<ExtensionManifest, RemoteClientError> {
        let session_id = self
            .session_id
            .clone()
            .ok_or(RemoteClientError::NotConnected)?;
        let expected = self
            .expected_checksum
            .clone()
            .unwrap_or_else(|| checksum_manifest(&self.remote.manifest));
        let resp = self
            .with_deadline(self.remote.exchange_manifest(ManifestExchangeRequest {
                session_id,
                expected_checksum: expected.clone(),
            }))
            .await?;
        if resp.manifest_checksum != expected {
            return Err(RemoteClientError::ChecksumMismatch);
        }
        if !verify_manifest_signature(
            &self.manifest_signing_key,
            &resp.manifest_checksum,
            &resp.manifest_signature,
        ) {
            return Err(RemoteClientError::BadManifestSignature);
        }
        let manifest: ExtensionManifest = serde_json::from_str(&resp.manifest_json)
            .map_err(|_| RemoteClientError::InvalidManifest)?;
        Ok(manifest)
    }

    pub async fn grant_capabilities(
        &mut self,
        capabilities: impl IntoIterator<Item = impl Into<String>>,
        ttl: Duration,
    ) -> Result<CapabilityToken, RemoteClientError> {
        let session_id = self
            .session_id
            .clone()
            .ok_or(RemoteClientError::NotConnected)?;
        let caps: Vec<String> = capabilities.into_iter().map(Into::into).collect();
        let resp = self
            .with_deadline(self.remote.grant_capabilities(CapabilityGrantRequest {
                session_id,
                capabilities: caps,
                expires_unix_ms: now_unix_ms() + ttl.as_millis() as i64,
            }))
            .await?;
        let token = CapabilityToken::decode(&resp.token).map_err(FakeRemoteError::Capability)?;
        self.capability_token = Some(resp.token);
        Ok(token)
    }

    pub async fn health(&self) -> Result<RemoteHealth, RemoteClientError> {
        let session_id = self
            .session_id
            .clone()
            .ok_or(RemoteClientError::NotConnected)?;
        self.with_deadline(self.remote.health(HealthRequest { session_id }))
            .await
    }

    pub async fn query(
        &self,
        capability: &str,
        operation: &str,
        payload_json: &str,
        nonce: &str,
    ) -> Result<RemoteContributionResponse, RemoteClientError> {
        let session_id = self
            .session_id
            .clone()
            .ok_or(RemoteClientError::NotConnected)?;
        let token = self.capability_token.clone().unwrap_or_default();
        let req = RemoteContributionRequest {
            session_id,
            capability_token: token,
            capability: capability.into(),
            operation: operation.into(),
            payload_json: payload_json.into(),
            nonce: nonce.into(),
            expires_unix_ms: now_unix_ms() + 30_000,
            trace_parent: Some("00-trace".into()),
        };
        self.with_deadline(self.remote.query_resource(req)).await
    }

    pub async fn drain(&mut self) -> Result<DrainResponse, RemoteClientError> {
        let session_id = self
            .session_id
            .clone()
            .ok_or(RemoteClientError::NotConnected)?;
        let resp = self
            .with_deadline(self.remote.drain(DrainRequest {
                session_id,
                grace_ms: 100,
            }))
            .await?;
        Ok(resp)
    }

    async fn with_deadline<T, F>(&self, fut: F) -> Result<T, RemoteClientError>
    where
        F: std::future::Future<Output = Result<T, FakeRemoteError>>,
    {
        match tokio::time::timeout(self.request_timeout, fut).await {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(FakeRemoteError::Cancelled)) => Err(RemoteClientError::Cancelled),
            Ok(Err(e)) => Err(RemoteClientError::Remote(e)),
            Err(_) => Err(RemoteClientError::DeadlineExceeded),
        }
    }
}
