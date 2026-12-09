use std::io::Cursor;

use bytes::Bytes;
use forge_contracts::storage::ObjectByteStream;
use forge_module_storage::{
    inspect_upload_stream, resolve_upload_policy, seeded_upload_boundary, seeded_upload_policies,
    EffectiveUploadPolicy, FileFormat, InspectionError,
};
use futures_util::stream;
use image::{DynamicImage, ImageFormat};

fn default_policy() -> EffectiveUploadPolicy {
    let boundary = seeded_upload_boundary();
    let policy = seeded_upload_policies()
        .into_iter()
        .find(|policy| policy.key == "default")
        .unwrap();
    resolve_upload_policy(&boundary, &policy).unwrap()
}

fn encode_png(width: u32, height: u32) -> Vec<u8> {
    let mut output = Cursor::new(Vec::new());
    DynamicImage::new_rgba8(width, height)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

fn stream(bytes: Vec<u8>) -> ObjectByteStream {
    Box::pin(stream::iter(vec![Ok(Bytes::from(bytes))]))
}

async fn inspect_bytes(
    bytes: Vec<u8>,
    expected: FileFormat,
    policy: EffectiveUploadPolicy,
) -> Result<forge_module_storage::InspectedFile, InspectionError> {
    inspect_upload_stream(stream(bytes), expected, &policy, 64_000_000).await
}

#[tokio::test]
async fn png_named_jpeg_is_rejected() {
    let err = inspect_bytes(encode_png(2, 2), FileFormat::Jpeg, default_policy())
        .await
        .unwrap_err();
    assert!(matches!(err, InspectionError::FormatMismatch { .. }));
}

#[tokio::test]
async fn oversized_image_dimensions_are_rejected() {
    let mut policy = default_policy();
    policy.max_image_width = 40;
    policy.max_image_height = 40;
    policy.max_image_pixels = 1600;
    let err = inspect_bytes(encode_png(64, 64), FileFormat::Png, policy)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("dimensions"), "{err}");
}

#[tokio::test]
async fn json_file_must_parse_as_json() {
    let err = inspect_bytes(b"not json".to_vec(), FileFormat::Json, default_policy())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("JSON"), "{err}");
}

#[tokio::test]
async fn txt_rejects_binary_control_bytes() {
    let err = inspect_bytes(
        b"hello\x00world".to_vec(),
        FileFormat::Txt,
        default_policy(),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("binary"), "{err}");
}

#[tokio::test]
async fn csv_requires_a_header_and_valid_records() {
    let err = inspect_bytes(
        b"name,value\nalice\n".to_vec(),
        FileFormat::Csv,
        default_policy(),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("CSV"), "{err}");
}

#[tokio::test]
async fn stream_larger_than_policy_is_rejected() {
    let mut policy = default_policy();
    policy.max_file_bytes = 4;
    let err = inspect_bytes(b"hello".to_vec(), FileFormat::Txt, policy)
        .await
        .unwrap_err();
    assert!(matches!(err, InspectionError::TooLarge));
}

#[tokio::test]
async fn valid_png_returns_canonical_metadata() {
    let inspected = inspect_bytes(encode_png(3, 2), FileFormat::Png, default_policy())
        .await
        .unwrap();
    assert_eq!(inspected.format, FileFormat::Png);
    assert_eq!(inspected.content_type, "image/png");
    assert_eq!(inspected.image_width, Some(3));
    assert_eq!(inspected.image_height, Some(2));
    assert_eq!(inspected.image_pixels, Some(6));
    assert_eq!(inspected.sha256.len(), 64);
}
