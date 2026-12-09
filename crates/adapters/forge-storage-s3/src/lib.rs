//! S3/OSS-compatible [`ObjectStore`] adapter backed by OpenDAL.

use forge_contracts::storage::{
    ObjectBackendRef, ObjectByteStream, ObjectKey, ObjectMetadata, ObjectRead, ObjectStore,
    ObjectStoreError, ObjectStoreFuture, PutObject, SignUploadRequest, SignedUpload,
    UploadDelivery,
};
use forge_storage::{map_opendal_error, OpendalObjectStore};
use opendal::services::S3;
use opendal::Operator;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum S3AddressingStyle {
    Path,
    VirtualHost,
}

impl S3AddressingStyle {
    fn as_str(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::VirtualHost => "virtual_host",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum S3CredentialMode {
    Ambient,
    Static,
    AssumeRole,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3Config {
    pub bucket: String,
    pub region: String,
    pub endpoint: Option<String>,
    pub prefix: String,
    pub addressing_style: S3AddressingStyle,
    pub allow_http: bool,
    pub credential_mode: S3CredentialMode,
    pub access_key_id: Option<String>,
    pub secret_access_key: Option<String>,
    pub session_token: Option<String>,
    pub role_arn: Option<String>,
    pub external_id: Option<String>,
}

impl S3Config {
    fn validate(&self) -> Result<(), ObjectStoreError> {
        if self.bucket.trim().is_empty() {
            return Err(ObjectStoreError::Invalid("S3 bucket is required".into()));
        }
        if self.region.trim().is_empty() {
            return Err(ObjectStoreError::Invalid("S3 region is required".into()));
        }
        if let Some(endpoint) = self.endpoint.as_deref() {
            let endpoint = endpoint.trim();
            if endpoint.is_empty() {
                return Err(ObjectStoreError::Invalid(
                    "S3 endpoint must not be empty".into(),
                ));
            }
            if endpoint.starts_with("http://") && !self.allow_http {
                return Err(ObjectStoreError::Invalid(
                    "plaintext S3 endpoint requires allow_http=true".into(),
                ));
            }
            if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
                return Err(ObjectStoreError::Invalid(
                    "S3 endpoint must use http:// or https://".into(),
                ));
            }
        }
        match self.credential_mode {
            S3CredentialMode::Ambient => {}
            S3CredentialMode::Static => {
                if self
                    .access_key_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .is_none()
                    || self
                        .secret_access_key
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .is_none()
                {
                    return Err(ObjectStoreError::Invalid(
                        "static S3 credentials require access_key_id and secret_access_key".into(),
                    ));
                }
            }
            S3CredentialMode::AssumeRole => {
                if self
                    .role_arn
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .is_none()
                {
                    return Err(ObjectStoreError::Invalid(
                        "assume_role S3 credentials require role_arn".into(),
                    ));
                }
            }
        }
        Ok(())
    }
}

pub struct S3ObjectStore {
    inner: OpendalObjectStore,
}

impl S3ObjectStore {
    pub fn connect(config: S3Config) -> Result<Self, ObjectStoreError> {
        config.validate()?;
        let backend = ObjectBackendRef {
            provider: "s3".into(),
            fingerprint: Self::fingerprint(&config),
        };
        let mut builder = S3::default()
            .bucket(config.bucket.trim())
            .region(config.region.trim())
            .root(config.prefix.trim_matches('/'));
        if let Some(endpoint) = config.endpoint.as_deref() {
            builder = builder.endpoint(endpoint.trim().trim_end_matches('/'));
        }
        if config.addressing_style == S3AddressingStyle::VirtualHost {
            builder = builder.enable_virtual_host_style();
        }
        match config.credential_mode {
            S3CredentialMode::Ambient => {}
            S3CredentialMode::Static | S3CredentialMode::AssumeRole => {
                if let (Some(access_key), Some(secret_key)) = (
                    config.access_key_id.as_deref(),
                    config.secret_access_key.as_deref(),
                ) {
                    builder = builder
                        .access_key_id(access_key)
                        .secret_access_key(secret_key);
                    if let Some(token) = config.session_token.as_deref() {
                        builder = builder.session_token(token);
                    }
                }
            }
        }
        if config.credential_mode == S3CredentialMode::AssumeRole {
            builder = builder.role_arn(config.role_arn.as_deref().unwrap_or_default());
            if let Some(external_id) = config.external_id.as_deref() {
                builder = builder.external_id(external_id);
            }
        }
        let operator = Operator::new(builder).map_err(map_opendal_error)?.finish();
        Ok(Self {
            inner: OpendalObjectStore::new(operator, backend),
        })
    }

    pub fn backend_ref(&self) -> &ObjectBackendRef {
        self.inner.backend_ref()
    }

    pub fn fingerprint(config: &S3Config) -> String {
        let identity = format!(
            "s3|{}|{}|{}|{}|{}|{}",
            config.endpoint.as_deref().unwrap_or("aws-default"),
            config.bucket.trim(),
            config.region.trim(),
            config.prefix.trim_matches('/'),
            config.addressing_style.as_str(),
            config.allow_http,
        );
        format!("s3:{}", hex::encode(Sha256::digest(identity.as_bytes())))
    }
}

impl ObjectStore for S3ObjectStore {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        self.inner.put(object)
    }

    fn put_stream<'a>(
        &'a self,
        key: ObjectKey,
        content_type: String,
        max_bytes: u64,
        body: ObjectByteStream,
    ) -> ObjectStoreFuture<'a, ObjectMetadata> {
        self.inner.put_stream(key, content_type, max_bytes, body)
    }

    fn open<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectRead> {
        self.inner.open(key)
    }

    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
        self.inner.head(key)
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()> {
        self.inner.delete(key)
    }

    fn sign_upload<'a>(&'a self, req: SignUploadRequest) -> ObjectStoreFuture<'a, SignedUpload> {
        Box::pin(async move {
            if req.ttl.is_zero() {
                return Err(ObjectStoreError::Invalid(
                    "upload ttl must be greater than zero".into(),
                ));
            }
            let presigned = self
                .inner
                .operator()
                .presign_write_with(req.key.as_str(), req.ttl)
                .content_type(&req.content_type)
                .await
                .map_err(map_opendal_error)?;
            if presigned.method() != http::Method::PUT {
                return Err(ObjectStoreError::Backend(
                    "S3 presigner returned a non-PUT request".into(),
                ));
            }
            let url = presigned.uri().to_string();
            if !url.contains("X-Amz-Algorithm=")
                || !url.contains("X-Amz-Credential=")
                || !url.contains("X-Amz-Signature=")
            {
                return Err(ObjectStoreError::Backend(
                    "S3 presigner returned an unsigned URL".into(),
                ));
            }
            let headers = presigned
                .header()
                .iter()
                .filter_map(|(name, value)| {
                    value
                        .to_str()
                        .ok()
                        .map(|value| (name.as_str().to_ascii_lowercase(), value.to_string()))
                })
                .collect::<BTreeMap<_, _>>();
            Ok(SignedUpload {
                key: req.key,
                delivery: UploadDelivery::Direct,
                url,
                expires_at_unix_ms: forge_contracts::storage::now_unix_ms()
                    .saturating_add(req.ttl.as_millis() as u64),
                content_type: req.content_type,
                max_bytes: req.max_bytes,
                headers,
            })
        })
    }
}
