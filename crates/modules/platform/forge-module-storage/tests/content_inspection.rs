use std::io::{Cursor, Write};

use bytes::Bytes;
use forge_contracts::storage::ObjectByteStream;
use forge_module_storage::{
    inspect_upload_stream, resolve_upload_policy, seeded_upload_boundary, seeded_upload_policies,
    EffectiveUploadPolicy, FileFormat, InspectionError,
};
use futures_util::stream;
use image::{DynamicImage, ImageFormat};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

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

fn plain_zip_bytes() -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        writer
            .start_file("readme.txt", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"hello").unwrap();
        writer.finish().unwrap();
    }
    cursor.into_inner()
}

fn openxml_bytes(primary_part: &str, macro_part: Option<&str>) -> Vec<u8> {
    let content_type = match primary_part {
        "word/document.xml" => {
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
        }
        "xl/workbook.xml" => {
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"
        }
        "ppt/presentation.xml" => {
            "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"
        }
        other => panic!("unsupported primary part fixture: {other}"),
    };
    let mut content_types = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/{primary_part}" ContentType="{content_type}"/>
"#
    );
    if let Some(macro_part) = macro_part {
        content_types.push_str(&format!(
            r#"  <Override PartName="/{macro_part}" ContentType="application/vnd.ms-office.vbaProject"/>
"#
        ));
    }
    content_types.push_str("</Types>");

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        writer
            .start_file("[Content_Types].xml", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(content_types.as_bytes()).unwrap();
        writer
            .start_file(primary_part, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"<root/>").unwrap();
        if let Some(macro_part) = macro_part {
            writer
                .start_file(macro_part, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"vba").unwrap();
        }
        writer.finish().unwrap();
    }
    cursor.into_inner()
}

#[tokio::test]
async fn plain_zip_named_docx_is_rejected() {
    let err = inspect_bytes(plain_zip_bytes(), FileFormat::Docx, default_policy())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Open XML"), "{err}");
}

#[tokio::test]
async fn docx_with_macro_payload_is_rejected() {
    let docx = openxml_bytes("word/document.xml", Some("word/vbaProject.bin"));
    let err = inspect_bytes(docx, FileFormat::Docx, default_policy())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("macro"), "{err}");
}

#[tokio::test]
async fn pdf_extension_without_pdf_structure_is_rejected() {
    let err = inspect_bytes(b"<html/>".to_vec(), FileFormat::Pdf, default_policy())
        .await
        .unwrap_err();
    assert!(matches!(err, InspectionError::FormatMismatch { .. }));
}

#[tokio::test]
async fn valid_docx_and_zip_are_accepted() {
    let docx = openxml_bytes("word/document.xml", None);
    let inspected = inspect_bytes(docx, FileFormat::Docx, default_policy())
        .await
        .unwrap();
    assert_eq!(inspected.format, FileFormat::Docx);
    assert!(inspected.content_type.contains("wordprocessingml"));

    let zip = plain_zip_bytes();
    let inspected = inspect_bytes(zip, FileFormat::Zip, default_policy())
        .await
        .unwrap();
    assert_eq!(inspected.format, FileFormat::Zip);
    assert_eq!(inspected.content_type, "application/zip");
}

#[tokio::test]
async fn valid_pdf_is_accepted() {
    let pdf = b"%PDF-1.4\n1 0 obj<<>>endobj\ntrailer<<>>\nstartxref\n0\n%%EOF\n";
    let inspected = inspect_bytes(pdf.to_vec(), FileFormat::Pdf, default_policy())
        .await
        .unwrap();
    assert_eq!(inspected.format, FileFormat::Pdf);
    assert_eq!(inspected.content_type, "application/pdf");
}
