use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use super::{InspectedContent, InspectionError};
use crate::FileFormat;

pub(super) fn inspect_json(path: &Path) -> Result<InspectedContent, InspectionError> {
    let file = File::open(path).map_err(text_io_error)?;
    serde_json::from_reader::<_, serde_json::Value>(BufReader::new(file))
        .map_err(|error| InspectionError::InvalidText(format!("invalid JSON: {error}")))?;
    Ok(content(FileFormat::Json))
}

pub(super) fn inspect_csv(path: &Path) -> Result<InspectedContent, InspectionError> {
    let file = File::open(path).map_err(text_io_error)?;
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .from_reader(BufReader::new(file));
    if reader
        .headers()
        .map_err(|error| InspectionError::InvalidText(format!("invalid CSV: {error}")))?
        .is_empty()
    {
        return Err(InspectionError::InvalidText("CSV has no header".into()));
    }
    for (index, record) in reader.records().enumerate() {
        if index >= 100_000 {
            return Err(InspectionError::InvalidText(
                "CSV exceeds 100000 data rows".into(),
            ));
        }
        record.map_err(|error| {
            InspectionError::InvalidText(format!("invalid CSV record: {error}"))
        })?;
    }
    Ok(content(FileFormat::Csv))
}

pub(super) fn inspect_text(path: &Path) -> Result<InspectedContent, InspectionError> {
    let file = File::open(path).map_err(text_io_error)?;
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = reader.read_until(b'\n', &mut line).map_err(text_io_error)?;
        if read == 0 {
            break;
        }
        let text = std::str::from_utf8(&line)
            .map_err(|_| InspectionError::InvalidText("TXT is not valid UTF-8".into()))?;
        if text
            .chars()
            .any(|character| character.is_control() && !matches!(character, '\n' | '\r' | '\t'))
        {
            return Err(InspectionError::InvalidText(
                "TXT contains binary control characters".into(),
            ));
        }
    }
    Ok(content(FileFormat::Txt))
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

fn text_io_error(error: std::io::Error) -> InspectionError {
    InspectionError::InvalidText(error.to_string())
}
