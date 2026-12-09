use std::path::Path;

use image::{ImageFormat, ImageReader, Limits};

use super::{InspectedContent, InspectionError};
use crate::{EffectiveUploadPolicy, FileFormat};

pub(super) fn inspect(
    path: &Path,
    expected: FileFormat,
    policy: &EffectiveUploadPolicy,
    absolute_max_image_pixels: u64,
) -> Result<InspectedContent, InspectionError> {
    let reader = ImageReader::open(path)
        .map_err(|error| InspectionError::InvalidImage(error.to_string()))?
        .with_guessed_format()
        .map_err(|error| InspectionError::InvalidImage(error.to_string()))?;
    let actual_format = reader.format().and_then(map_image_format);
    if actual_format != Some(expected) {
        return Err(InspectionError::FormatMismatch {
            expected,
            actual: actual_format,
        });
    }
    let (width, height) = reader
        .into_dimensions()
        .map_err(|error| InspectionError::InvalidImage(error.to_string()))?;
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    if width > policy.max_image_width
        || height > policy.max_image_height
        || pixels > policy.max_image_pixels
        || pixels > absolute_max_image_pixels
    {
        return Err(InspectionError::InvalidImage(
            "image dimensions or pixel count exceed policy".into(),
        ));
    }
    if policy
        .min_image_width
        .is_some_and(|minimum| width < minimum)
        || policy
            .min_image_height
            .is_some_and(|minimum| height < minimum)
    {
        return Err(InspectionError::InvalidImage(
            "image dimensions are below policy minimum".into(),
        ));
    }

    let max_pixels = policy.max_image_pixels.min(absolute_max_image_pixels);
    let mut reader = ImageReader::open(path)
        .map_err(|error| InspectionError::InvalidImage(error.to_string()))?
        .with_guessed_format()
        .map_err(|error| InspectionError::InvalidImage(error.to_string()))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(policy.max_image_width);
    limits.max_image_height = Some(policy.max_image_height);
    limits.max_alloc = Some(max_pixels.saturating_mul(4));
    reader.limits(limits);
    let decoded = reader
        .decode()
        .map_err(|error| InspectionError::InvalidImage(error.to_string()))?;
    if decoded.width() != width || decoded.height() != height {
        return Err(InspectionError::InvalidImage(
            "image dimensions changed during decode".into(),
        ));
    }

    Ok(InspectedContent {
        format: expected,
        content_type: expected.descriptor().content_type.into(),
        image_width: Some(width),
        image_height: Some(height),
        image_pixels: Some(pixels),
    })
}

fn map_image_format(format: ImageFormat) -> Option<FileFormat> {
    match format {
        ImageFormat::Jpeg => Some(FileFormat::Jpeg),
        ImageFormat::Png => Some(FileFormat::Png),
        ImageFormat::Gif => Some(FileFormat::Gif),
        ImageFormat::WebP => Some(FileFormat::Webp),
        _ => None,
    }
}
