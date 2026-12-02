use forge_contracts::storage::{ObjectStore, PutObject};
use forge_storage_s3::{S3Config, S3ObjectStore};
use std::time::Duration;

fn test_config() -> S3Config {
    S3Config {
        bucket: "forge-test".into(),
        region: "us-east-1".into(),
        endpoint: Some("http://127.0.0.1:9000".into()),
        prefix: "objects".into(),
        signing_key: b"s3-test-key".to_vec(),
        public_base_url: "https://forge.local/storage/proxy".into(),
    }
}

#[tokio::test]
async fn fake_s3_put_get_round_trip() {
    let store = S3ObjectStore::fake(test_config());
    let key = store.object_key_for("report.pdf").unwrap();
    assert!(key.as_str().starts_with("objects/"));
    assert!(key.as_str().ends_with(".pdf"));

    store
        .put(PutObject {
            key: key.clone(),
            bytes: b"%PDF-1.4".to_vec(),
            content_type: "application/pdf".into(),
        })
        .await
        .unwrap();
    let bytes = store.get_bytes(&key).await.unwrap();
    assert_eq!(bytes, b"%PDF-1.4");
    let head = store.head(&key).await.unwrap();
    assert_eq!(head.content_type, "application/pdf");
}

#[tokio::test]
async fn fake_s3_signed_urls() {
    let store = S3ObjectStore::fake(test_config());
    let key = store.object_key_for("img.png").unwrap();
    let up = store
        .sign_upload(forge_contracts::storage::SignUploadRequest {
            key: key.clone(),
            content_type: "image/png".into(),
            max_bytes: 2048,
            ttl: Duration::from_secs(60),
        })
        .await
        .unwrap();
    assert!(up.url.contains("token="));
    let down = store
        .sign_download(forge_contracts::storage::SignDownloadRequest {
            key,
            ttl: Duration::from_secs(60),
            sensitive: true,
        })
        .await
        .unwrap();
    assert!(down.via_proxy);
}

#[tokio::test]
#[cfg(feature = "live")]
async fn live_presign_urls_contain_aws_signature() {
    use forge_contracts::storage::{SignDownloadRequest, SignUploadRequest};

    let config = S3Config {
        bucket: "forge-presign".into(),
        region: "us-east-1".into(),
        endpoint: None,
        prefix: "objects".into(),
        signing_key: Vec::new(),
        public_base_url: "https://unused.example".into(),
    };
    let store = S3ObjectStore::connect_static(
        config,
        "AKIAIOSFODNN7EXAMPLE",
        "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
    )
    .await
    .expect("static credentials");
    let key = store.object_key_for("photo.png").unwrap();

    let up = store
        .sign_upload(SignUploadRequest {
            key: key.clone(),
            content_type: "image/png".into(),
            max_bytes: 1024,
            ttl: Duration::from_secs(120),
        })
        .await
        .unwrap();
    assert!(
        up.url.contains("X-Amz-Algorithm=")
            && up.url.contains("X-Amz-Credential=")
            && up.url.contains("X-Amz-Signature="),
        "upload URL must be SDK-presigned, got {}",
        up.url
    );
    assert!(up.url.contains("X-Amz-Expires=120") || up.url.contains("X-Amz-Expires%3D120"));

    let down = store
        .sign_download(SignDownloadRequest {
            key,
            ttl: Duration::from_secs(90),
            sensitive: false,
        })
        .await
        .unwrap();
    assert!(
        down.url.contains("X-Amz-Algorithm=")
            && down.url.contains("X-Amz-Credential=")
            && down.url.contains("X-Amz-Signature="),
        "download URL must be SDK-presigned, got {}",
        down.url
    );

    let err = store
        .sign_upload(SignUploadRequest {
            key: store.object_key_for("z.bin").unwrap(),
            content_type: "application/octet-stream".into(),
            max_bytes: 1,
            ttl: Duration::from_secs(0),
        })
        .await
        .expect_err("zero TTL must fail");
    assert!(
        format!("{err:?}").to_ascii_lowercase().contains("ttl")
            || format!("{err}").to_ascii_lowercase().contains("ttl")
            || format!("{err:?}").to_ascii_lowercase().contains("expir"),
        "{err}"
    );
}

#[tokio::test]
#[ignore = "requires live S3 credentials and feature `live`"]
async fn live_s3_put_get() {
    let config = S3Config::from_env().expect("env");
    #[cfg(feature = "live")]
    {
        let store = S3ObjectStore::connect_live(config).await.expect("connect");
        let key = store.object_key_for("ci.txt").unwrap();
        store
            .put(PutObject {
                key: key.clone(),
                bytes: b"live".to_vec(),
                content_type: "text/plain".into(),
            })
            .await
            .unwrap();
        assert_eq!(store.get_bytes(&key).await.unwrap(), b"live");
        store.delete(&key).await.unwrap();
    }
    #[cfg(not(feature = "live"))]
    {
        let _ = config;
        panic!("enable feature live for this ignored test");
    }
}
