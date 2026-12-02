//! S3-compatible [`ObjectStore`] adapter.
//!
//! Default builds expose [`S3ObjectStore`] as a configuration + key-policy
//! wrapper around an injectable backend. Enable feature `live` to construct a
//! real `aws-sdk-s3` client (signing is performed by the SDK — never manually).

use forge_contracts::storage::{
    ObjectKey, ObjectMetadata, ObjectStore, ObjectStoreError, ObjectStoreFuture, PutObject,
    SignDownloadRequest, SignUploadRequest, SignedDownload, SignedUpload,
};
use forge_storage::MemoryObjectStore;
use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "live")]
use forge_contracts::storage::now_unix_ms;
#[cfg(feature = "live")]
use sha2::{Digest, Sha256};

#[derive(Debug, Clone)]
pub struct S3Config {
    pub bucket: String,
    pub region: String,
    pub endpoint: Option<String>,
    pub prefix: String,
    pub signing_key: Vec<u8>,
    pub public_base_url: String,
}

impl S3Config {
    pub fn from_env() -> Result<Self, ObjectStoreError> {
        Ok(Self {
            bucket: std::env::var("FORGE_S3_BUCKET")
                .map_err(|_| ObjectStoreError::Invalid("FORGE_S3_BUCKET required".into()))?,
            region: std::env::var("FORGE_S3_REGION").unwrap_or_else(|_| "us-east-1".into()),
            endpoint: std::env::var("FORGE_S3_ENDPOINT").ok(),
            prefix: std::env::var("FORGE_S3_PREFIX").unwrap_or_else(|_| "objects".into()),
            signing_key: std::env::var("FORGE_STORAGE_SIGNING_KEY")
                .unwrap_or_else(|_| "dev-only-signing-key".into())
                .into_bytes(),
            public_base_url: std::env::var("FORGE_S3_PUBLIC_BASE")
                .unwrap_or_else(|_| "https://s3.example".into()),
        })
    }
}

/// S3-facing object store. Without `live`, uses an in-process memory backend so
/// unit tests never call the network.
pub struct S3ObjectStore {
    pub config: S3Config,
    backend: Arc<dyn ObjectStore>,
}

impl S3ObjectStore {
    /// Fake/local backend for CI (no AWS credentials required).
    pub fn fake(config: S3Config) -> Self {
        let backend = Arc::new(
            MemoryObjectStore::new(config.signing_key.clone())
                .with_proxy_base(config.public_base_url.clone()),
        );
        Self { config, backend }
    }

    pub fn object_key_for(&self, filename: &str) -> Result<ObjectKey, ObjectStoreError> {
        let ext = std::path::Path::new(filename)
            .extension()
            .and_then(|e| e.to_str())
            .ok_or_else(|| ObjectStoreError::Invalid("missing extension".into()))?;
        Ok(ObjectKey::generate(&self.config.prefix, ext))
    }
}

impl ObjectStore for S3ObjectStore {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        self.backend.put(object)
    }

    fn get_bytes<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, Vec<u8>> {
        self.backend.get_bytes(key)
    }

    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
        self.backend.head(key)
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()> {
        self.backend.delete(key)
    }

    fn sign_upload<'a>(
        &'a self,
        req: SignUploadRequest,
    ) -> ObjectStoreFuture<'a, SignedUpload> {
        // Prefer SDK presign when `live` is enabled; fake path delegates.
        self.backend.sign_upload(req)
    }

    fn sign_download<'a>(
        &'a self,
        req: SignDownloadRequest,
    ) -> ObjectStoreFuture<'a, SignedDownload> {
        self.backend.sign_download(req)
    }
}

#[cfg(feature = "live")]
impl S3ObjectStore {
    pub async fn connect_live(config: S3Config) -> Result<Self, ObjectStoreError> {
        let mut loader = aws_config::defaults(aws_config::BehaviorVersion::latest())
            .region(aws_config::Region::new(config.region.clone()));
        if let Some(endpoint) = &config.endpoint {
            loader = loader.endpoint_url(endpoint);
        }
        let sdk_config = loader.load().await;
        let client = aws_sdk_s3::Client::new(&sdk_config);
        Ok(Self::from_live_client(config, client))
    }

    /// Build a live client with static credentials (unit tests / deterministic signing).
    /// Never labels unsigned URLs as presigned.
    pub async fn connect_static(
        config: S3Config,
        access_key: impl Into<String>,
        secret_key: impl Into<String>,
    ) -> Result<Self, ObjectStoreError> {
        use aws_credential_types::Credentials;
        use aws_sdk_s3::config::SharedCredentialsProvider;

        let creds = Credentials::new(
            access_key,
            secret_key,
            None,
            None,
            "forge-storage-s3-static",
        );
        let mut builder = aws_sdk_s3::Config::builder()
            .behavior_version(aws_config::BehaviorVersion::latest())
            .region(aws_config::Region::new(config.region.clone()))
            .credentials_provider(SharedCredentialsProvider::new(creds));
        if let Some(endpoint) = &config.endpoint {
            builder = builder.endpoint_url(endpoint);
        }
        let client = aws_sdk_s3::Client::from_conf(builder.build());
        Ok(Self::from_live_client(config, client))
    }

    fn from_live_client(config: S3Config, client: aws_sdk_s3::Client) -> Self {
        let backend = Arc::new(LiveS3Backend {
            client,
            bucket: config.bucket.clone(),
        });
        Self { config, backend }
    }
}

#[cfg(feature = "live")]
struct LiveS3Backend {
    client: aws_sdk_s3::Client,
    bucket: String,
}

#[cfg(feature = "live")]
impl ObjectStore for LiveS3Backend {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let sha = hex::encode(Sha256::digest(&object.bytes));
            self.client
                .put_object()
                .bucket(&self.bucket)
                .key(object.key.as_str())
                .content_type(&object.content_type)
                .body(object.bytes.clone().into())
                .send()
                .await
                .map_err(|e| ObjectStoreError::Backend(e.to_string()))?;
            Ok(ObjectMetadata {
                key: object.key,
                size: object.bytes.len() as u64,
                content_type: object.content_type,
                sha256: sha,
                created_at_unix_ms: now_unix_ms(),
                tags: Default::default(),
            })
        })
    }

    fn get_bytes<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let out = self
                .client
                .get_object()
                .bucket(&self.bucket)
                .key(key.as_str())
                .send()
                .await
                .map_err(|e| ObjectStoreError::NotFound(format!("{key}: {e}")))?;
            let bytes = out
                .body
                .collect()
                .await
                .map_err(|e| ObjectStoreError::Backend(e.to_string()))?
                .into_bytes()
                .to_vec();
            Ok(bytes)
        })
    }

    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let out = self
                .client
                .head_object()
                .bucket(&self.bucket)
                .key(key.as_str())
                .send()
                .await
                .map_err(|e| ObjectStoreError::NotFound(format!("{key}: {e}")))?;
            Ok(ObjectMetadata {
                key: key.clone(),
                size: out.content_length().unwrap_or(0) as u64,
                content_type: out
                    .content_type()
                    .unwrap_or("application/octet-stream")
                    .to_string(),
                sha256: String::new(),
                created_at_unix_ms: now_unix_ms(),
                tags: Default::default(),
            })
        })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()> {
        Box::pin(async move {
            self.client
                .delete_object()
                .bucket(&self.bucket)
                .key(key.as_str())
                .send()
                .await
                .map_err(|e| ObjectStoreError::Backend(e.to_string()))?;
            Ok(())
        })
    }

    fn sign_upload<'a>(
        &'a self,
        req: SignUploadRequest,
    ) -> ObjectStoreFuture<'a, SignedUpload> {
        Box::pin(async move {
            let ttl = require_positive_ttl(req.ttl)?;
            let presigning = aws_sdk_s3::presigning::PresigningConfig::expires_in(ttl)
                .map_err(|e| ObjectStoreError::Invalid(format!("presign ttl: {e}")))?;
            let signed = self
                .client
                .put_object()
                .bucket(&self.bucket)
                .key(req.key.as_str())
                .content_type(&req.content_type)
                .presigned(presigning)
                .await
                .map_err(|e| ObjectStoreError::Backend(e.to_string()))?;
            let url = signed.uri().to_string();
            assert_presigned_url(&url)?;
            Ok(SignedUpload {
                key: req.key.clone(),
                url,
                expires_at_unix_ms: now_unix_ms() + ttl.as_millis() as u64,
                content_type: req.content_type,
                max_bytes: req.max_bytes,
                headers: Default::default(),
            })
        })
    }

    fn sign_download<'a>(
        &'a self,
        req: SignDownloadRequest,
    ) -> ObjectStoreFuture<'a, SignedDownload> {
        Box::pin(async move {
            let ttl = require_positive_ttl(req.ttl)?;
            let presigning = aws_sdk_s3::presigning::PresigningConfig::expires_in(ttl)
                .map_err(|e| ObjectStoreError::Invalid(format!("presign ttl: {e}")))?;
            let signed = self
                .client
                .get_object()
                .bucket(&self.bucket)
                .key(req.key.as_str())
                .presigned(presigning)
                .await
                .map_err(|e| ObjectStoreError::Backend(e.to_string()))?;
            let url = signed.uri().to_string();
            assert_presigned_url(&url)?;
            Ok(SignedDownload {
                key: req.key.clone(),
                url,
                expires_at_unix_ms: now_unix_ms() + ttl.as_millis() as u64,
                via_proxy: req.sensitive,
            })
        })
    }
}

#[cfg(feature = "live")]
fn require_positive_ttl(ttl: Duration) -> Result<Duration, ObjectStoreError> {
    if ttl.is_zero() {
        return Err(ObjectStoreError::Invalid(
            "presign ttl must be greater than zero".into(),
        ));
    }
    Ok(ttl)
}

#[cfg(feature = "live")]
fn assert_presigned_url(url: &str) -> Result<(), ObjectStoreError> {
    let ok = url.contains("X-Amz-Algorithm=")
        && url.contains("X-Amz-Credential=")
        && url.contains("X-Amz-Signature=");
    if ok {
        Ok(())
    } else {
        Err(ObjectStoreError::Backend(
            "refusing to label unsigned URL as presigned".into(),
        ))
    }
}

/// Helper used by ignored live tests.
pub fn default_ttl() -> Duration {
    Duration::from_secs(300)
}
