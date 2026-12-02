use forge_contracts::{PlatformVersion, PLATFORM_API_VERSION};
use forge_extension_api::ApiVersionRange;
use forge_extension_remote::{
    checksum_manifest, remote_manifest, AuthMode, CapabilityError, FakeRemoteError,
    FakeRemoteExtension, RemoteClientError, RemoteExtensionClient,
};
use std::sync::Arc;
use std::time::Duration;

fn demo_remote() -> Arc<FakeRemoteExtension> {
    Arc::new(FakeRemoteExtension::new(remote_manifest(
        "forge.extension.demo",
        "0.1.0",
        "https://ext.example/v1",
    )))
}

#[tokio::test]
async fn manifest_compatibility() {
    let remote = demo_remote();
    let mut client = RemoteExtensionClient::connect(remote.clone());
    let hs = client
        .handshake(&PLATFORM_API_VERSION.to_string())
        .await
        .expect("handshake");
    assert_eq!(hs.extension_id, "forge.extension.demo");
    let manifest = client.exchange_manifest().await.expect("manifest");
    assert!(manifest.api_version.accepts(&PLATFORM_API_VERSION));

    let mut bad = remote_manifest("forge.extension.demo", "0.1.0", "https://ext.example/v1");
    bad.api_version = ApiVersionRange {
        minimum: PlatformVersion::new(2, 0, 0),
        maximum_exclusive: Some(PlatformVersion::new(3, 0, 0)),
    };
    let remote = Arc::new(FakeRemoteExtension::new(bad));
    let mut client = RemoteExtensionClient::connect(remote);
    let err = client
        .handshake(&PLATFORM_API_VERSION.to_string())
        .await
        .expect_err("incompatible");
    assert!(err.to_string().contains("incompatible") || err.to_string().contains("manifest"));
}

#[tokio::test]
async fn capability_negotiation() {
    let remote = demo_remote();
    let mut client = RemoteExtensionClient::connect(remote);
    client
        .handshake(&PLATFORM_API_VERSION.to_string())
        .await
        .unwrap();
    let token = client
        .grant_capabilities(["resource.query", "resource.read"], Duration::from_secs(60))
        .await
        .expect("grant");
    assert!(token.require("resource.query").is_ok());
    assert!(token.require("admin.write").is_err());

    let err = client
        .grant_capabilities(["not.declared"], Duration::from_secs(60))
        .await
        .expect_err("undeclared");
    assert!(err.to_string().contains("not declared"));
}

#[tokio::test]
async fn signed_token_and_mtls_authentication() {
    for mode in [AuthMode::SignedToken, AuthMode::Mtls] {
        let remote = demo_remote();
        let mut client = RemoteExtensionClient::connect(remote).with_auth(mode);
        client
            .handshake(&PLATFORM_API_VERSION.to_string())
            .await
            .unwrap();
        client.exchange_manifest().await.unwrap();
        client
            .grant_capabilities(["resource.query"], Duration::from_secs(60))
            .await
            .unwrap();
        let resp = client
            .query("resource.query", "list", "{}", "nonce-auth-1")
            .await
            .expect("query");
        assert!(resp.payload_json.contains("resource.query"));
    }
}

#[tokio::test]
async fn unsigned_requires_dev_flag() {
    let remote = demo_remote();
    let mut client = RemoteExtensionClient::connect(remote)
        .with_auth(AuthMode::UnsignedDev)
        .with_allow_unsigned(false);
    let err = client
        .handshake(&PLATFORM_API_VERSION.to_string())
        .await
        .expect_err("blocked");
    assert!(matches!(
        err,
        RemoteClientError::Remote(FakeRemoteError::Capability(
            CapabilityError::UnsignedForbidden
        ))
    ));

    let remote = Arc::new(
        FakeRemoteExtension::new(remote_manifest(
            "forge.extension.demo",
            "0.1.0",
            "https://ext.example/v1",
        ))
        .with_allow_unsigned(true),
    );
    let mut client = RemoteExtensionClient::connect(remote)
        .with_auth(AuthMode::UnsignedDev)
        .with_allow_unsigned(true);
    client
        .handshake(&PLATFORM_API_VERSION.to_string())
        .await
        .expect("dev unsigned ok");
}

#[tokio::test]
async fn signed_manifest_checksum_verification() {
    let remote = demo_remote();
    let good = checksum_manifest(&remote.manifest);
    let mut client = RemoteExtensionClient::connect(remote.clone()).with_expected_checksum(good);
    client
        .handshake(&PLATFORM_API_VERSION.to_string())
        .await
        .unwrap();
    client.exchange_manifest().await.expect("checksum ok");

    let mut client =
        RemoteExtensionClient::connect(remote).with_expected_checksum("deadbeef");
    client
        .handshake(&PLATFORM_API_VERSION.to_string())
        .await
        .unwrap();
    let err = client.exchange_manifest().await.expect_err("bad checksum");
    assert!(
        matches!(err, RemoteClientError::Remote(_)) || matches!(err, RemoteClientError::ChecksumMismatch)
            || err.to_string().contains("checksum")
    );
}

#[tokio::test]
async fn replay_nonce_validation() {
    let remote = demo_remote();
    let mut client = RemoteExtensionClient::connect(remote);
    client
        .handshake(&PLATFORM_API_VERSION.to_string())
        .await
        .unwrap();
    client
        .grant_capabilities(["resource.query"], Duration::from_secs(60))
        .await
        .unwrap();
    client
        .query("resource.query", "list", "{}", "same-nonce")
        .await
        .unwrap();
    let err = client
        .query("resource.query", "list", "{}", "same-nonce")
        .await
        .expect_err("replay");
    assert!(matches!(
        err,
        RemoteClientError::Remote(FakeRemoteError::Capability(CapabilityError::Replay))
    ));
}

#[tokio::test]
async fn health_and_shutdown() {
    let remote = demo_remote();
    let mut client = RemoteExtensionClient::connect(remote);
    client
        .handshake(&PLATFORM_API_VERSION.to_string())
        .await
        .unwrap();
    let health = client.health().await.expect("health");
    assert_eq!(health.status, "ok");
    let drained = client.drain().await.expect("drain");
    assert!(drained.drained);
    let health = client.health().await.expect("stopped");
    assert_eq!(health.status, "stopped");
    let err = client
        .query("resource.query", "list", "{}", "after-drain")
        .await
        .expect_err("drained");
    assert!(err.to_string().contains("drained"));
}

#[tokio::test]
async fn unauthorized_capability_access() {
    let remote = demo_remote();
    let mut client = RemoteExtensionClient::connect(remote);
    client
        .handshake(&PLATFORM_API_VERSION.to_string())
        .await
        .unwrap();
    client
        .grant_capabilities(["resource.read"], Duration::from_secs(60))
        .await
        .unwrap();
    let err = client
        .query("resource.query", "list", "{}", "unauth-1")
        .await
        .expect_err("missing capability");
    assert!(matches!(
        err,
        RemoteClientError::Remote(FakeRemoteError::Capability(CapabilityError::NotGranted(_)))
    ));
}

#[tokio::test]
async fn rejects_database_credential_smuggling() {
    let remote = demo_remote();
    let mut client = RemoteExtensionClient::connect(remote);
    client
        .handshake(&PLATFORM_API_VERSION.to_string())
        .await
        .unwrap();
    client
        .grant_capabilities(["resource.query"], Duration::from_secs(60))
        .await
        .unwrap();
    let err = client
        .query(
            "resource.query",
            "list",
            r#"{"DATABASE_URL":"postgres://secret"}"#,
            "db-1",
        )
        .await
        .expect_err("isolation");
    assert!(err.to_string().contains("database"));
}

#[tokio::test]
async fn invalid_response_schema() {
    let remote = Arc::new(
        FakeRemoteExtension::new(remote_manifest(
            "forge.extension.demo",
            "0.1.0",
            "https://ext.example/v1",
        ))
        .with_invalid_schema(true),
    );
    let mut client = RemoteExtensionClient::connect(remote);
    client
        .handshake(&PLATFORM_API_VERSION.to_string())
        .await
        .unwrap();
    let err = client.exchange_manifest().await.expect_err("bad schema");
    assert!(matches!(err, RemoteClientError::InvalidManifest));
}

#[tokio::test]
async fn timeout_and_cancellation() {
    let remote = Arc::new(
        FakeRemoteExtension::new(remote_manifest(
            "forge.extension.demo",
            "0.1.0",
            "https://ext.example/v1",
        ))
        .with_force_timeout(true),
    );
    let mut client =
        RemoteExtensionClient::connect(remote).with_timeout(Duration::from_millis(50));
    let err = client
        .handshake(&PLATFORM_API_VERSION.to_string())
        .await
        .expect_err("deadline");
    assert!(matches!(err, RemoteClientError::DeadlineExceeded));
}
