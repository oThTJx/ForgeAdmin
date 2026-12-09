use forge_contracts::storage::{ObjectKey, ObjectStore, ObjectStoreError, SignUploadRequest};
use forge_storage_s3::{S3AddressingStyle, S3Config, S3CredentialMode, S3ObjectStore};
use std::time::Duration;

fn static_config(style: S3AddressingStyle, endpoint: &str) -> S3Config {
    S3Config {
        bucket: "forge-test".into(),
        region: "auto".into(),
        endpoint: Some(endpoint.into()),
        prefix: "objects".into(),
        addressing_style: style,
        allow_http: endpoint.starts_with("http://"),
        credential_mode: S3CredentialMode::Static,
        access_key_id: Some("AKIAIOSFODNN7EXAMPLE".into()),
        secret_access_key: Some("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into()),
        session_token: None,
        role_arn: None,
        external_id: None,
    }
}

async fn presign(store: &S3ObjectStore) -> forge_contracts::storage::SignedUpload {
    store
        .sign_upload(SignUploadRequest {
            intent_id: "intent-1".into(),
            key: ObjectKey::new("photo.png").unwrap(),
            content_type: "image/png".into(),
            max_bytes: 2048,
            ttl: Duration::from_secs(120),
        })
        .await
        .expect("presign")
}

#[tokio::test]
async fn path_style_presign_targets_endpoint_bucket_and_key() {
    let store = S3ObjectStore::connect(static_config(
        S3AddressingStyle::Path,
        "http://127.0.0.1:9000",
    ))
    .expect("connect");
    let signed = presign(&store).await;
    assert!(signed
        .url
        .starts_with("http://127.0.0.1:9000/forge-test/objects/photo.png?"));
}

#[tokio::test]
async fn virtual_host_presign_puts_bucket_in_host() {
    let store = S3ObjectStore::connect(static_config(
        S3AddressingStyle::VirtualHost,
        "https://s3.example.com",
    ))
    .expect("connect");
    let signed = presign(&store).await;
    assert!(signed
        .url
        .starts_with("https://forge-test.s3.example.com/objects/photo.png?"));
}

#[tokio::test]
async fn presign_binds_content_type_header() {
    let store = S3ObjectStore::connect(static_config(
        S3AddressingStyle::Path,
        "https://s3.example.com",
    ))
    .expect("connect");
    let signed = presign(&store).await;
    assert_eq!(
        signed.headers.get("content-type").map(String::as_str),
        Some("image/png")
    );
    assert_eq!(signed.content_type, "image/png");
}

#[tokio::test]
async fn presign_requires_real_sigv4_query() {
    let store = S3ObjectStore::connect(static_config(
        S3AddressingStyle::Path,
        "https://s3.example.com",
    ))
    .expect("connect");
    let signed = presign(&store).await;
    assert!(signed.url.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"));
    assert!(signed.url.contains("X-Amz-Credential="));
    assert!(signed.url.contains("X-Amz-Signature="));
    assert!(signed.url.contains("X-Amz-Expires=120"));
}

#[test]
fn plain_http_endpoint_requires_opt_in() {
    let mut config = static_config(S3AddressingStyle::Path, "http://127.0.0.1:9000");
    config.allow_http = false;
    assert!(matches!(
        S3ObjectStore::connect(config),
        Err(ObjectStoreError::Invalid(_))
    ));
}

#[test]
fn static_credentials_require_access_and_secret() {
    let mut config = static_config(S3AddressingStyle::Path, "https://s3.example.com");
    config.secret_access_key = None;
    assert!(matches!(
        S3ObjectStore::connect(config),
        Err(ObjectStoreError::Invalid(_))
    ));
}

#[test]
fn assume_role_requires_role_arn() {
    let mut config = static_config(S3AddressingStyle::Path, "https://s3.example.com");
    config.credential_mode = S3CredentialMode::AssumeRole;
    config.role_arn = None;
    assert!(matches!(
        S3ObjectStore::connect(config),
        Err(ObjectStoreError::Invalid(_))
    ));
}

#[test]
fn fingerprint_changes_with_identity_not_secrets() {
    let base = static_config(S3AddressingStyle::Path, "https://s3.example.com");
    let mut rotated = base.clone();
    rotated.access_key_id = Some("rotated-access".into());
    rotated.secret_access_key = Some("rotated-secret".into());
    assert_eq!(
        S3ObjectStore::fingerprint(&base),
        S3ObjectStore::fingerprint(&rotated)
    );

    let mut moved = base.clone();
    moved.prefix = "archive".into();
    assert_ne!(
        S3ObjectStore::fingerprint(&base),
        S3ObjectStore::fingerprint(&moved)
    );
}
