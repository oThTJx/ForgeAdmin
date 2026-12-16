//! Upload policy domain: global guardrails, named policies, and resolution.

use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::format::FileFormat;

pub const DEFAULT_POLICY_KEY: &str = "default";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadBoundary {
    pub revision: u64,
    pub max_file_bytes: u64,
    pub allowed_formats: BTreeSet<FileFormat>,
    pub max_image_width: u32,
    pub max_image_height: u32,
    pub max_image_pixels: u64,
    pub quota_bytes_per_owner: u64,
    pub upload_intent_ttl_secs: u64,
    pub updated_at_unix: u64,
    pub updated_by: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UploadPolicyOverrides {
    pub max_file_bytes: Option<u64>,
    pub allowed_formats: Option<BTreeSet<FileFormat>>,
    pub min_image_width: Option<u32>,
    pub min_image_height: Option<u32>,
    pub max_image_width: Option<u32>,
    pub max_image_height: Option<u32>,
    pub max_image_pixels: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadPolicy {
    pub key: String,
    pub name_zh: String,
    pub name_en: String,
    pub description_zh: String,
    pub description_en: String,
    pub enabled: bool,
    pub built_in: bool,
    pub revision: u64,
    pub overrides: UploadPolicyOverrides,
    pub updated_at_unix: u64,
    pub updated_by: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveUploadPolicy {
    pub policy_key: String,
    pub boundary_revision: u64,
    pub policy_revision: u64,
    pub max_file_bytes: u64,
    pub allowed_formats: BTreeSet<FileFormat>,
    pub min_image_width: Option<u32>,
    pub min_image_height: Option<u32>,
    pub max_image_width: u32,
    pub max_image_height: u32,
    pub max_image_pixels: u64,
    pub quota_bytes_per_owner: u64,
    pub upload_intent_ttl_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyValidationError {
    FormatNotInBoundary(FileFormat),
    LimitExceedsBoundary { field: &'static str },
    InvalidImageBounds,
    InvalidPolicy(String),
    Serialization(String),
}

impl fmt::Display for PolicyValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FormatNotInBoundary(format) => {
                write!(
                    formatter,
                    "format {format:?} is not allowed by the global boundary"
                )
            }
            Self::LimitExceedsBoundary { field } => {
                write!(formatter, "{field} exceeds the global boundary")
            }
            Self::InvalidImageBounds => {
                formatter.write_str("image minimum bounds must not exceed maximum bounds")
            }
            Self::InvalidPolicy(message) => formatter.write_str(message),
            Self::Serialization(message) => {
                write!(formatter, "policy serialization failed: {message}")
            }
        }
    }
}

impl Error for PolicyValidationError {}

impl UploadBoundary {
    pub fn validate(&self) -> Result<(), PolicyValidationError> {
        if self.revision == 0 {
            return Err(PolicyValidationError::InvalidPolicy(
                "boundary revision must be positive".into(),
            ));
        }
        if self.max_file_bytes == 0 {
            return Err(PolicyValidationError::InvalidPolicy(
                "max_file_bytes must be positive".into(),
            ));
        }
        if self.allowed_formats.is_empty() {
            return Err(PolicyValidationError::InvalidPolicy(
                "allowed_formats must not be empty".into(),
            ));
        }
        if self.max_image_width == 0 || self.max_image_height == 0 || self.max_image_pixels == 0 {
            return Err(PolicyValidationError::InvalidImageBounds);
        }
        if self.upload_intent_ttl_secs == 0 {
            return Err(PolicyValidationError::InvalidPolicy(
                "upload_intent_ttl_secs must be positive".into(),
            ));
        }
        Ok(())
    }
}

pub fn resolve_upload_policy(
    boundary: &UploadBoundary,
    policy: &UploadPolicy,
) -> Result<EffectiveUploadPolicy, PolicyValidationError> {
    boundary.validate()?;

    let max_file_bytes = match policy.overrides.max_file_bytes {
        Some(0) => {
            return Err(PolicyValidationError::InvalidPolicy(
                "max_file_bytes must be positive".into(),
            ))
        }
        Some(value) if value > boundary.max_file_bytes => {
            return Err(PolicyValidationError::LimitExceedsBoundary {
                field: "max_file_bytes",
            })
        }
        Some(value) => value,
        None => boundary.max_file_bytes,
    };

    let allowed_formats = match &policy.overrides.allowed_formats {
        Some(formats) if formats.is_empty() => {
            return Err(PolicyValidationError::InvalidPolicy(
                "allowed_formats must not be empty".into(),
            ))
        }
        Some(formats) => {
            for format in formats {
                if !boundary.allowed_formats.contains(format) {
                    return Err(PolicyValidationError::FormatNotInBoundary(*format));
                }
            }
            formats.clone()
        }
        None => boundary.allowed_formats.clone(),
    };

    let max_image_width = resolve_bounded_image_limit(
        "max_image_width",
        boundary.max_image_width,
        policy.overrides.max_image_width,
    )?;
    let max_image_height = resolve_bounded_image_limit(
        "max_image_height",
        boundary.max_image_height,
        policy.overrides.max_image_height,
    )?;
    let max_image_pixels = resolve_bounded_image_limit(
        "max_image_pixels",
        boundary.max_image_pixels,
        policy.overrides.max_image_pixels,
    )?;

    validate_optional_minimum("min_image_width", policy.overrides.min_image_width)?;
    validate_optional_minimum("min_image_height", policy.overrides.min_image_height)?;
    if policy
        .overrides
        .min_image_width
        .is_some_and(|minimum| minimum > max_image_width)
        || policy
            .overrides
            .min_image_height
            .is_some_and(|minimum| minimum > max_image_height)
    {
        return Err(PolicyValidationError::InvalidImageBounds);
    }

    Ok(EffectiveUploadPolicy {
        policy_key: policy.key.clone(),
        boundary_revision: boundary.revision,
        policy_revision: policy.revision,
        max_file_bytes,
        allowed_formats,
        min_image_width: policy.overrides.min_image_width,
        min_image_height: policy.overrides.min_image_height,
        max_image_width,
        max_image_height,
        max_image_pixels,
        quota_bytes_per_owner: boundary.quota_bytes_per_owner,
        upload_intent_ttl_secs: boundary.upload_intent_ttl_secs,
    })
}

impl EffectiveUploadPolicy {
    pub fn digest(&self) -> Result<String, PolicyValidationError> {
        let bytes = serde_json::to_vec(self)
            .map_err(|error| PolicyValidationError::Serialization(error.to_string()))?;
        Ok(hex::encode(Sha256::digest(bytes)))
    }
}

pub fn seeded_upload_boundary() -> UploadBoundary {
    UploadBoundary {
        revision: 1,
        max_file_bytes: 20 * 1024 * 1024,
        allowed_formats: FileFormat::ALL.iter().copied().collect(),
        max_image_width: 8192,
        max_image_height: 8192,
        max_image_pixels: 32_000_000,
        quota_bytes_per_owner: 0,
        upload_intent_ttl_secs: 900,
        updated_at_unix: 0,
        updated_by: "system".into(),
    }
}

pub fn seeded_upload_policies() -> Vec<UploadPolicy> {
    vec![
        UploadPolicy {
            key: DEFAULT_POLICY_KEY.into(),
            name_zh: "默认文件".into(),
            name_en: "Default files".into(),
            description_zh: "继承全局上传边界。".into(),
            description_en: "Inherits the global upload boundary.".into(),
            enabled: true,
            built_in: true,
            revision: 1,
            overrides: UploadPolicyOverrides::default(),
            updated_at_unix: 0,
            updated_by: "system".into(),
        },
        UploadPolicy {
            key: "image".into(),
            name_zh: "普通图片".into(),
            name_en: "Images".into(),
            description_zh: "JPEG、PNG、WebP 和 GIF 图片。".into(),
            description_en: "JPEG, PNG, WebP, and GIF images.".into(),
            enabled: true,
            built_in: true,
            revision: 1,
            overrides: UploadPolicyOverrides {
                allowed_formats: Some(formats(&[
                    FileFormat::Jpeg,
                    FileFormat::Png,
                    FileFormat::Webp,
                    FileFormat::Gif,
                ])),
                max_image_width: Some(8192),
                max_image_height: Some(8192),
                max_image_pixels: Some(32_000_000),
                ..UploadPolicyOverrides::default()
            },
            updated_at_unix: 0,
            updated_by: "system".into(),
        },
        UploadPolicy {
            key: "avatar".into(),
            name_zh: "头像".into(),
            name_en: "Avatar".into(),
            description_zh: "适用于用户头像和成员资料图片。".into(),
            description_en: "For user and member profile images.".into(),
            enabled: true,
            built_in: true,
            revision: 1,
            overrides: UploadPolicyOverrides {
                max_file_bytes: Some(2 * 1024 * 1024),
                allowed_formats: Some(formats(&[
                    FileFormat::Jpeg,
                    FileFormat::Png,
                    FileFormat::Webp,
                ])),
                min_image_width: Some(64),
                min_image_height: Some(64),
                max_image_width: Some(2048),
                max_image_height: Some(2048),
                max_image_pixels: Some(4_000_000),
            },
            updated_at_unix: 0,
            updated_by: "system".into(),
        },
        UploadPolicy {
            key: "document".into(),
            name_zh: "办公文档".into(),
            name_en: "Documents".into(),
            description_zh: "PDF、文本、JSON 和 Office 文档。".into(),
            description_en: "PDF, text, JSON, and Office documents.".into(),
            enabled: true,
            built_in: true,
            revision: 1,
            overrides: UploadPolicyOverrides {
                allowed_formats: Some(formats(&[
                    FileFormat::Pdf,
                    FileFormat::Txt,
                    FileFormat::Csv,
                    FileFormat::Json,
                    FileFormat::Docx,
                    FileFormat::Xlsx,
                    FileFormat::Pptx,
                ])),
                ..UploadPolicyOverrides::default()
            },
            updated_at_unix: 0,
            updated_by: "system".into(),
        },
    ]
}

fn formats(formats: &[FileFormat]) -> BTreeSet<FileFormat> {
    formats.iter().copied().collect()
}

fn resolve_bounded_image_limit<T>(
    field: &'static str,
    boundary: T,
    override_value: Option<T>,
) -> Result<T, PolicyValidationError>
where
    T: Copy + PartialEq + PartialOrd + Default,
{
    let zero = T::default();
    match override_value {
        Some(value) if value == zero => Err(PolicyValidationError::InvalidPolicy(format!(
            "{field} must be positive"
        ))),
        Some(value) if value > boundary => {
            Err(PolicyValidationError::LimitExceedsBoundary { field })
        }
        Some(value) => Ok(value),
        None => Ok(boundary),
    }
}

fn validate_optional_minimum(
    field: &'static str,
    value: Option<u32>,
) -> Result<(), PolicyValidationError> {
    if value == Some(0) {
        return Err(PolicyValidationError::InvalidPolicy(format!(
            "{field} must be positive"
        )));
    }
    Ok(())
}
