use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::Reader;
use zip::read::ZipArchive;

use super::{InspectedContent, InspectionError};
use crate::FileFormat;

const MAX_ZIP_ENTRIES: usize = 4_096;
const MAX_CONTENT_TYPES_BYTES: u64 = 256 * 1024;
const PDF_TAIL_WINDOW: u64 = 2_048;

pub(super) fn inspect_pdf(path: &Path) -> Result<InspectedContent, InspectionError> {
    let mut file = File::open(path).map_err(io_error)?;
    let mut header = [0u8; 8];
    let read = file.read(&mut header).map_err(io_error)?;
    if read < 5 || !header.starts_with(b"%PDF-") {
        return Err(InspectionError::FormatMismatch {
            expected: FileFormat::Pdf,
            actual: detect_format_hint(path),
        });
    }

    let len = file.metadata().map_err(io_error)?.len();
    if len < 5 {
        return Err(InspectionError::FormatMismatch {
            expected: FileFormat::Pdf,
            actual: None,
        });
    }
    let start = len.saturating_sub(PDF_TAIL_WINDOW);
    file.seek(SeekFrom::Start(start)).map_err(io_error)?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).map_err(io_error)?;
    if !contains_ascii_ci(&tail, b"%%EOF") {
        return Err(InspectionError::FormatMismatch {
            expected: FileFormat::Pdf,
            actual: None,
        });
    }

    Ok(content(FileFormat::Pdf))
}

pub(super) fn inspect_zip(path: &Path) -> Result<InspectedContent, InspectionError> {
    let mut archive = open_zip(path, FileFormat::Zip)?;
    scan_zip_bounds(&mut archive)?;
    Ok(content(FileFormat::Zip))
}

pub(super) fn inspect_openxml(
    path: &Path,
    expected: FileFormat,
) -> Result<InspectedContent, InspectionError> {
    let mut archive = open_zip(path, expected)?;
    scan_zip_bounds(&mut archive)?;

    let content_types = read_content_types(&mut archive)?;
    let parsed = parse_content_types(&content_types)?;
    let required = openxml_requirements(expected);

    if !parsed
        .overrides
        .iter()
        .any(|item| item.content_type == required.main_content_type)
    {
        return Err(InspectionError::InvalidContainer(
            "Open XML package is missing the required document content type".into(),
        ));
    }

    let primary = required.primary_part.trim_start_matches('/');
    if archive.by_name(primary).is_err() {
        return Err(InspectionError::InvalidContainer(format!(
            "Open XML package is missing primary part {primary}"
        )));
    }

    let has_macro = archive
        .file_names()
        .any(|name| name.to_ascii_lowercase().contains("vbaproject"))
        || parsed.overrides.iter().any(|item| {
            item.part_name.to_ascii_lowercase().contains("vbaproject")
                || item
                    .content_type
                    .to_ascii_lowercase()
                    .contains("vbaproject")
        });
    if has_macro {
        return Err(InspectionError::InvalidContainer(
            "Open XML macro payloads are not allowed".into(),
        ));
    }

    Ok(content(expected))
}

struct OpenXmlRequirements {
    main_content_type: &'static str,
    primary_part: &'static str,
}

fn openxml_requirements(expected: FileFormat) -> OpenXmlRequirements {
    match expected {
        FileFormat::Docx => OpenXmlRequirements {
            main_content_type:
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
            primary_part: "word/document.xml",
        },
        FileFormat::Xlsx => OpenXmlRequirements {
            main_content_type:
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
            primary_part: "xl/workbook.xml",
        },
        FileFormat::Pptx => OpenXmlRequirements {
            main_content_type:
                "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml",
            primary_part: "ppt/presentation.xml",
        },
        _ => unreachable!("openxml inspector only handles Open XML formats"),
    }
}

struct ContentTypeOverride {
    part_name: String,
    content_type: String,
}

struct ParsedContentTypes {
    overrides: Vec<ContentTypeOverride>,
}

fn open_zip(path: &Path, expected: FileFormat) -> Result<ZipArchive<File>, InspectionError> {
    let file = File::open(path).map_err(io_error)?;
    ZipArchive::new(file).map_err(|_| InspectionError::FormatMismatch {
        expected,
        actual: detect_format_hint(path),
    })
}

fn scan_zip_bounds<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<(), InspectionError> {
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(InspectionError::InvalidContainer(format!(
            "ZIP exceeds {MAX_ZIP_ENTRIES} entries"
        )));
    }
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|error| InspectionError::InvalidContainer(error.to_string()))?;
        if entry.encrypted() {
            return Err(InspectionError::InvalidContainer(
                "encrypted ZIP entries are not allowed".into(),
            ));
        }
    }
    Ok(())
}

fn read_content_types<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<Vec<u8>, InspectionError> {
    let mut entry = archive.by_name("[Content_Types].xml").map_err(|_| {
        InspectionError::InvalidContainer(
            "Open XML package is missing [Content_Types].xml".into(),
        )
    })?;
    if entry.size() > MAX_CONTENT_TYPES_BYTES {
        return Err(InspectionError::InvalidContainer(
            "Open XML [Content_Types].xml exceeds size limit".into(),
        ));
    }
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry
        .read_to_end(&mut bytes)
        .map_err(|error| InspectionError::InvalidContainer(error.to_string()))?;
    Ok(bytes)
}

fn parse_content_types(bytes: &[u8]) -> Result<ParsedContentTypes, InspectionError> {
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().trim_text(true);
    let mut overrides = Vec::new();
    let mut buffer = Vec::new();
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Empty(tag) | Event::Start(tag)) => {
                let local_name = tag.local_name();
                let local = String::from_utf8_lossy(local_name.as_ref());
                if local == "Override" {
                    let mut part_name = None;
                    let mut content_type = None;
                    for attr in tag.attributes().flatten() {
                        let attr_name = attr.key.local_name();
                        let key = String::from_utf8_lossy(attr_name.as_ref());
                        let value = attr
                            .decode_and_unescape_value(reader.decoder())
                            .map(|value| value.into_owned())
                            .unwrap_or_default();
                        match key.as_ref() {
                            "PartName" => part_name = Some(value),
                            "ContentType" => content_type = Some(value),
                            _ => {}
                        }
                    }
                    if let (Some(part_name), Some(content_type)) = (part_name, content_type) {
                        overrides.push(ContentTypeOverride {
                            part_name,
                            content_type,
                        });
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(error) => {
                return Err(InspectionError::InvalidContainer(format!(
                    "invalid Open XML content types: {error}"
                )));
            }
            _ => {}
        }
        buffer.clear();
    }
    Ok(ParsedContentTypes { overrides })
}

fn detect_format_hint(path: &Path) -> Option<FileFormat> {
    let mut file = File::open(path).ok()?;
    let mut buffer = [0u8; 512];
    let read = file.read(&mut buffer).ok()?;
    let kind = infer::get(&buffer[..read])?;
    match kind.mime_type() {
        "application/pdf" => Some(FileFormat::Pdf),
        "application/zip" | "application/x-zip-compressed" => Some(FileFormat::Zip),
        "image/jpeg" => Some(FileFormat::Jpeg),
        "image/png" => Some(FileFormat::Png),
        "image/gif" => Some(FileFormat::Gif),
        "image/webp" => Some(FileFormat::Webp),
        _ => None,
    }
}

fn content(format: FileFormat) -> InspectedContent {
    InspectedContent {
        format,
        content_type: format.descriptor().content_type.into(),
        image_width: None,
        image_height: None,
        image_pixels: None,
    }
}

fn contains_ascii_ci(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

fn io_error(error: std::io::Error) -> InspectionError {
    InspectionError::Internal(error.to_string())
}
