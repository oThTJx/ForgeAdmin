//! In-process fake remote extension for protocol conformance tests.

use crate::capability::{now_unix_ms, AuthMode, CapabilityError, CapabilityToken};
use crate::protocol::*;
use forge_contracts::PLATFORM_API_VERSION;
use forge_extension_api::{ApiVersionRange, ExtensionKind, ExtensionManifest};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::time::Duration;
use thiserror::Error;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum FakeRemoteError {
    #[error("{0}")]
    Protocol(String),
    #[error(transparent)]
    Capability(#[from] CapabilityError),
    #[error("invalid response schema: {0}")]
    InvalidSchema(String),
    #[error("operation timed out")]
    Timeout,
    #[error("cancelled")]
    Cancelled,
}

#[derive(Debug, Clone)]
struct Session {
    auth_mode: AuthMode,
    #[allow(dead_code)]
    client_nonce: String,
    #[allow(dead_code)]
    server_nonce: String,
    drained: bool,
}

/// Configurable fake remote extension used by [`crate::RemoteExtensionClient`].
pub struct FakeRemoteExtension {
    pub manifest: ExtensionManifest,
    pub signing_key: Vec<u8>,
    pub manifest_signing_key: Vec<u8>,
    pub allow_unsigned: bool,
    pub latency: Duration,
    pub force_invalid_schema: bool,
    pub force_timeout: bool,
    sessions: Mutex<HashMap<String, Session>>,
    seen_nonces: Mutex<BTreeSet<String>>,
}

impl FakeRemoteExtension {
    pub fn new(manifest: ExtensionManifest) -> Self {
        assert_eq!(manifest.kind, ExtensionKind::Remote);
        Self {
            manifest,
            signing_key: b"forge-test-capability-key".to_vec(),
            manifest_signing_key: b"forge-test-manifest-key".to_vec(),
            allow_unsigned: false,
            latency: Duration::from_millis(0),
            force_invalid_schema: false,
            force_timeout: false,
            sessions: Mutex::new(HashMap::new()),
            seen_nonces: Mutex::new(BTreeSet::new()),
        }
    }

    pub fn with_allow_unsigned(mut self, yes: bool) -> Self {
        self.allow_unsigned = yes;
        self
    }

    pub fn with_latency(mut self, latency: Duration) -> Self {
        self.latency = latency;
        self
    }

    pub fn with_invalid_schema(mut self, yes: bool) -> Self {
        self.force_invalid_schema = yes;
        self
    }

    pub fn with_force_timeout(mut self, yes: bool) -> Self {
        self.force_timeout = yes;
        self
    }

    pub fn manifest_checksum(&self) -> String {
        checksum_manifest(&self.manifest)
    }

    pub fn manifest_signature(&self) -> String {
        sign_manifest(&self.manifest_signing_key, &self.manifest_checksum())
    }

    pub async fn handshake(
        &self,
        req: HandshakeRequest,
    ) -> Result<HandshakeResponse, FakeRemoteError> {
        self.maybe_delay().await?;
        let auth = AuthMode::parse(&req.auth_mode)
            .ok_or_else(|| FakeRemoteError::Protocol("unknown auth_mode".into()))?;
        if auth == AuthMode::UnsignedDev && !self.allow_unsigned {
            return Err(CapabilityError::UnsignedForbidden.into());
        }
        let platform = PLATFORM_API_VERSION;
        if !self.manifest.api_version.accepts(&platform) {
            return Err(FakeRemoteError::Protocol(format!(
                "incompatible api range for platform {platform}"
            )));
        }
        // Also reject when the advertised platform version string is outside range.
        if let Ok(parsed) = parse_platform_version(&req.platform_api_version) {
            if !self.manifest.api_version.accepts(&parsed) {
                return Err(FakeRemoteError::Protocol(
                    "manifest incompatible with advertised platform version".into(),
                ));
            }
        }
        let session_id = Uuid::new_v4().to_string();
        let server_nonce = Uuid::new_v4().to_string();
        self.sessions.lock().expect("poison").insert(
            session_id.clone(),
            Session {
                auth_mode: auth,
                client_nonce: req.client_nonce,
                server_nonce: server_nonce.clone(),
                drained: false,
            },
        );
        Ok(HandshakeResponse {
            extension_id: self.manifest.id.as_str().to_string(),
            extension_version: self.manifest.version.clone(),
            server_nonce,
            session_id,
        })
    }

    pub async fn exchange_manifest(
        &self,
        req: ManifestExchangeRequest,
    ) -> Result<ManifestExchangeResponse, FakeRemoteError> {
        self.maybe_delay().await?;
        self.require_session(&req.session_id)?;
        let checksum = self.manifest_checksum();
        if checksum != req.expected_checksum {
            return Err(FakeRemoteError::Protocol(
                "signed manifest checksum mismatch".into(),
            ));
        }
        let signature = self.manifest_signature();
        if !verify_manifest_signature(&self.manifest_signing_key, &checksum, &signature) {
            return Err(FakeRemoteError::Protocol(
                "manifest signature invalid".into(),
            ));
        }
        if self.force_invalid_schema {
            return Ok(ManifestExchangeResponse {
                manifest_json: "{not-json".into(),
                manifest_checksum: checksum,
                manifest_signature: signature,
            });
        }
        Ok(ManifestExchangeResponse {
            manifest_json: serde_json::to_string(&self.manifest)
                .map_err(|e| FakeRemoteError::Protocol(e.to_string()))?,
            manifest_checksum: checksum,
            manifest_signature: signature,
        })
    }

    pub async fn grant_capabilities(
        &self,
        req: CapabilityGrantRequest,
    ) -> Result<CapabilityGrantResponse, FakeRemoteError> {
        self.maybe_delay().await?;
        let session = self.require_session(&req.session_id)?;
        if session.auth_mode == AuthMode::UnsignedDev && !self.allow_unsigned {
            return Err(CapabilityError::UnsignedForbidden.into());
        }
        let declared: BTreeSet<_> = self.manifest.capabilities.iter().cloned().collect();
        for cap in &req.capabilities {
            if !declared.contains(cap) {
                return Err(FakeRemoteError::Protocol(format!(
                    "capability `{cap}` not declared by extension"
                )));
            }
        }
        let ttl_ms = (req.expires_unix_ms - now_unix_ms()).max(1);
        let token = CapabilityToken::issue(
            &self.signing_key,
            self.manifest.id.as_str(),
            &req.session_id,
            req.capabilities,
            Duration::from_millis(ttl_ms as u64),
            Uuid::new_v4().to_string(),
        );
        Ok(CapabilityGrantResponse {
            token: token.encode(),
        })
    }

    pub async fn health(&self, req: HealthRequest) -> Result<RemoteHealth, FakeRemoteError> {
        self.maybe_delay().await?;
        let session = self.require_session(&req.session_id)?;
        let status = if session.drained {
            "stopped"
        } else {
            "ok"
        };
        Ok(RemoteHealth {
            status: status.into(),
            detail: None,
        })
    }

    pub async fn query_resource(
        &self,
        req: RemoteContributionRequest,
    ) -> Result<RemoteContributionResponse, FakeRemoteError> {
        self.maybe_delay().await?;
        let session = self.require_session(&req.session_id)?;
        if session.drained {
            return Err(FakeRemoteError::Protocol("session drained".into()));
        }
        if now_unix_ms() > req.expires_unix_ms {
            return Err(CapabilityError::RequestExpired.into());
        }
        {
            let mut seen = self.seen_nonces.lock().expect("poison");
            if !seen.insert(req.nonce.clone()) {
                return Err(CapabilityError::Replay.into());
            }
        }
        match session.auth_mode {
            AuthMode::UnsignedDev if self.allow_unsigned => {}
            AuthMode::UnsignedDev => return Err(CapabilityError::UnsignedForbidden.into()),
            AuthMode::SignedToken | AuthMode::Mtls => {
                let token = CapabilityToken::decode(&req.capability_token)?;
                token.verify(&self.signing_key, now_unix_ms())?;
                if token.session_id != req.session_id {
                    return Err(FakeRemoteError::Protocol("token session mismatch".into()));
                }
                token.require(&req.capability)?;
            }
        }
        // Isolation: reject any payload that smuggles a database URL / pool.
        if req.payload_json.contains("postgres://")
            || req.payload_json.contains("PgPool")
            || req.payload_json.contains("DATABASE_URL")
        {
            return Err(FakeRemoteError::Protocol(
                "remote extensions must not receive database credentials".into(),
            ));
        }
        if self.force_invalid_schema {
            return Err(FakeRemoteError::InvalidSchema(
                "response missing required payload_json".into(),
            ));
        }
        Ok(RemoteContributionResponse {
            payload_json: serde_json::json!({
                "operation": req.operation,
                "capability": req.capability,
                "echo": serde_json::from_str::<serde_json::Value>(&req.payload_json)
                    .unwrap_or(serde_json::Value::Null),
                "trace_parent": req.trace_parent,
            })
            .to_string(),
        })
    }

    pub async fn drain(&self, req: DrainRequest) -> Result<DrainResponse, FakeRemoteError> {
        self.maybe_delay().await?;
        let mut sessions = self.sessions.lock().expect("poison");
        let session = sessions
            .get_mut(&req.session_id)
            .ok_or_else(|| FakeRemoteError::Protocol("unknown session".into()))?;
        session.drained = true;
        let _ = req.grace_ms;
        Ok(DrainResponse { drained: true })
    }

    fn require_session(&self, session_id: &str) -> Result<Session, FakeRemoteError> {
        self.sessions
            .lock()
            .expect("poison")
            .get(session_id)
            .cloned()
            .ok_or_else(|| FakeRemoteError::Protocol("unknown session".into()))
    }

    async fn maybe_delay(&self) -> Result<(), FakeRemoteError> {
        if self.force_timeout {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            return Err(FakeRemoteError::Timeout);
        }
        if !self.latency.is_zero() {
            tokio::time::sleep(self.latency).await;
        }
        Ok(())
    }
}

pub fn checksum_manifest(manifest: &ExtensionManifest) -> String {
    let json = serde_json::to_vec(manifest).expect("manifest json");
    let digest = Sha256::digest(&json);
    hex::encode(digest)
}

pub fn sign_manifest(key: &[u8], checksum: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(key).expect("hmac key");
    mac.update(checksum.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

pub fn verify_manifest_signature(key: &[u8], checksum: &str, signature: &str) -> bool {
    sign_manifest(key, checksum) == signature
}

fn parse_platform_version(raw: &str) -> Result<forge_contracts::PlatformVersion, ()> {
    let mut parts = raw.trim_start_matches('v').split('.');
    let major: u16 = parts.next().ok_or(())?.parse().map_err(|_| ())?;
    let minor: u16 = parts.next().unwrap_or("0").parse().map_err(|_| ())?;
    let patch: u16 = parts.next().unwrap_or("0").parse().map_err(|_| ())?;
    Ok(forge_contracts::PlatformVersion::new(major, minor, patch))
}

/// Helper to build a remote-kind manifest for tests.
pub fn remote_manifest(id: &str, version: &str, endpoint: &str) -> ExtensionManifest {
    let mut m = ExtensionManifest::compiled(id, version);
    m.kind = ExtensionKind::Remote;
    m.endpoint = Some(endpoint.into());
    m.capabilities = vec![
        "resource.query".into(),
        "resource.read".into(),
        "health.check".into(),
    ];
    m.api_version = ApiVersionRange::major_1();
    m.validate().expect("valid remote manifest");
    m
}
