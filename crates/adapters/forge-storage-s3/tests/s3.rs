use forge_contracts::storage::ObjectStoreError;
use forge_storage_s3::{S3AddressingStyle, S3Config, S3CredentialMode, S3ObjectStore};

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

#[test]
fn path_and_virtual_host_addressing_construct() {
    S3ObjectStore::connect(static_config(
        S3AddressingStyle::Path,
        "http://127.0.0.1:9000",
    ))
    .expect("connect");
    S3ObjectStore::connect(static_config(
        S3AddressingStyle::VirtualHost,
        "https://s3.example.com",
    ))
    .expect("connect");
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
