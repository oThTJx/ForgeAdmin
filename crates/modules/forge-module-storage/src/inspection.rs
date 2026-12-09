//! Bounded file-content inspection.

mod container;
mod image;
mod text;

use std::error::Error;
use std::fmt;
use std::path::Path;

use forge_contracts::storage::ObjectByteStream;
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::policy::EffectiveUploadPolicy;
use crate::FileFormat;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectedFile {
    pub format: FileFormat,
    pub content_type: String,
    pub size: u64,
    pub sha256: String,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub image_pixels: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InspectionError {
    TooLarge,
    FormatMismatch {
        expected: FileFormat,
        actual: Option<FileFormat>,
    },
    InvalidImage(String),
    InvalidText(String),
    InvalidContainer(String),
    Unsupported(FileFormat),
    Internal(String),
}

impl fmt::Display for InspectionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => formatter.write_str("file exceeds upload policy"),
            Self::FormatMismatch { expected, actual } => {
                write!(formatter, "expected {expected:?}, detected {actual:?}")
            }
            Self::InvalidImage(message) => write!(formatter, "image rejected: {message}"),
            Self::InvalidText(message) => write!(formatter, "text rejected: {message}"),
            Self::InvalidContainer(message) => {
                write!(formatter, "container rejected: {message}")
            }
            Self::Unsupported(format) => {
                write!(
                    formatter,
                    "content inspection is not available for {format:?}"
                )
            }
            Self::Internal(message) => write!(formatter, "content inspection error: {message}"),
        }
    }
}

impl Error for InspectionError {}

pub(crate) struct InspectedContent {
    pub format: FileFormat,
    pub content_type: String,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub image_pixels: Option<u64>,
}

pub async fn inspect_upload_stream(
    mut body: ObjectByteStream,
    expected: FileFormat,
    policy: &EffectiveUploadPolicy,
    absolute_max_image_pixels: u64,
) -> Result<InspectedFile, InspectionError> {
    let temp = tokio::task::spawn_blocking(tempfile::NamedTempFile::new)
        .await
        .map_err(|error| InspectionError::Internal(error.to_string()))?
        .map_err(|error| InspectionError::Internal(error.to_string()))?;
    let std_file = temp
        .reopen()
        .map_err(|error| InspectionError::Internal(error.to_string()))?;
    let mut file = tokio::fs::File::from_std(std_file);
    let mut hasher = Sha256::new();
    let mut size = 0u64;
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|error| InspectionError::Internal(error.to_string()))?;
        size = size.saturating_add(chunk.len() as u64);
        if size > policy.max_file_bytes {
            return Err(InspectionError::TooLarge);
        }
        hasher.update(&chunk);
        file.write_all(&chunk)
            .await
            .map_err(|error| InspectionError::Internal(error.to_string()))?;
    }
    if size == 0 {
        return Err(InspectionError::InvalidText("empty file".into()));
    }
    file.flush()
        .await
        .map_err(|error| InspectionError::Internal(error.to_string()))?;
    drop(file);

    let policy = policy.clone();
    let path = temp.path().to_path_buf();
    let inspected = tokio::task::spawn_blocking(move || {
        inspect_path(&path, expected, &policy, absolute_max_image_pixels)
    })
    .await
    .map_err(|error| InspectionError::Internal(error.to_string()))??;
    drop(temp);

    Ok(InspectedFile {
        format: inspected.format,
        content_type: inspected.content_type,
        size,
        sha256: hex::encode(hasher.finalize()),
        image_width: inspected.image_width,
        image_height: inspected.image_height,
        image_pixels: inspected.image_pixels,
    })
}

fn inspect_path(
    path: &Path,
    expected: FileFormat,
    policy: &EffectiveUploadPolicy,
    absolute_max_image_pixels: u64,
) -> Result<InspectedContent, InspectionError> {
    if expected.is_image() {
        return image::inspect(path, expected, policy, absolute_max_image_pixels);
    }
    match expected {
        FileFormat::Json => text::inspect_json(path),
        FileFormat::Csv => text::inspect_csv(path),
        FileFormat::Txt => text::inspect_text(path),
        FileFormat::Pdf => container::inspect_pdf(path),
        FileFormat::Zip => container::inspect_zip(path),
        FileFormat::Docx | FileFormat::Xlsx | FileFormat::Pptx => {
            container::inspect_openxml(path, expected)
        }
        other => Err(InspectionError::Unsupported(other)),
    }
}
