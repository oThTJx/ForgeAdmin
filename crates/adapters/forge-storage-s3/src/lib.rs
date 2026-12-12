//! S3/OSS-compatible [`ObjectStore`] adapter backed by OpenDAL.

use forge_contracts::storage::{
    ObjectBackendRef, ObjectByteStream, ObjectKey, ObjectMetadata, ObjectRead, ObjectStore,
    ObjectStoreError, ObjectStoreFuture, PresignedUpload, PutObject,
};
use forge_storage::{map_opendal_error, OpendalObjectStore};
use opendal::services::S3;
use opendal::Operator;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Duration;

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
    pub public_endpoint: Option<String>,
    pub direct_upload: bool,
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
    fn validate_endpoint(
        endpoint: &str,
        allow_http: bool,
        label: &str,
    ) -> Result<(), ObjectStoreError> {
        let endpoint = endpoint.trim();
        if endpoint.is_empty() {
            return Err(ObjectStoreError::Invalid(format!(
                "{label} must not be empty"
            )));
        }
        if endpoint.starts_with("http://") && !allow_http {
            return Err(ObjectStoreError::Invalid(format!(
                "plaintext {label} requires allow_http=true"
            )));
        }
        if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
            return Err(ObjectStoreError::Invalid(format!(
                "{label} must use http:// or https://"
            )));
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), ObjectStoreError> {
        if self.bucket.trim().is_empty() {
            return Err(ObjectStoreError::Invalid("S3 bucket is required".into()));
        }
        if self.region.trim().is_empty() {
            return Err(ObjectStoreError::Invalid("S3 region is required".into()));
        }
        if let Some(endpoint) = self.endpoint.as_deref() {
            Self::validate_endpoint(endpoint, self.allow_http, "S3 endpoint")?;
        }
        if let Some(endpoint) = self.public_endpoint.as_deref() {
            Self::validate_endpoint(endpoint, self.allow_http, "S3 public_endpoint")?;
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

fn build_operator(config: &S3Config, endpoint: Option<&str>) -> Result<Operator, ObjectStoreError> {
    let mut builder = S3::default()
        .bucket(config.bucket.trim())
        .region(config.region.trim())
        .root(config.prefix.trim_matches('/'));
    if let Some(endpoint) = endpoint {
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
    Operator::new(builder).map_err(map_opendal_error)
}

pub struct S3ObjectStore {
    inner: OpendalObjectStore,
    presign_inner: Option<OpendalObjectStore>,
}

impl S3ObjectStore {
    pub fn connect(config: S3Config) -> Result<Self, ObjectStoreError> {
        config.validate()?;
        let backend = ObjectBackendRef {
            provider: "s3".into(),
            fingerprint: Self::fingerprint(&config),
        };
        let operator = build_operator(&config, config.endpoint.as_deref())?;
        let inner = OpendalObjectStore::new(operator, backend.clone());
        let presign_inner = if config.direct_upload {
            let endpoint = config
                .public_endpoint
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .or(config.endpoint.as_deref());
            let operator = build_operator(&config, endpoint)?;
            Some(OpendalObjectStore::new(operator, backend))
        } else {
            None
        };
        Ok(Self {
            inner,
            presign_inner,
        })
    }

    pub fn backend_ref(&self) -> &ObjectBackendRef {
        self.inner.backend_ref()
    }

    pub fn fingerprint(config: &S3Config) -> String {
        let identity = json!({
            "endpoint": config.endpoint.as_deref().unwrap_or("aws-default"),
            "bucket": config.bucket.trim(),
            "region": config.region.trim(),
            "prefix": config.prefix.trim_matches('/'),
            "addressing_style": config.addressing_style.as_str(),
            "allow_http": config.allow_http,
        })
        .to_string();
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

    fn presign_put<'a>(
        &'a self,
        key: &'a ObjectKey,
        content_type: &'a str,
        expires: Duration,
    ) -> ObjectStoreFuture<'a, PresignedUpload> {
        Box::pin(async move {
            let Some(presign) = self.presign_inner.as_ref() else {
                return Err(ObjectStoreError::Unsupported("presign_put".into()));
            };
            presign.presign_put(key, content_type, expires).await
        })
    }

    fn open_range<'a>(
        &'a self,
        key: &'a ObjectKey,
        start: u64,
        end_inclusive: u64,
    ) -> ObjectStoreFuture<'a, ObjectRead> {
        self.inner.open_range(key, start, end_inclusive)
    }
}
