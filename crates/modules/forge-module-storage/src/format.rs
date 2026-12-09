//! Closed file-format catalog shared by policy and content validation.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileFormat {
    Jpeg,
    Png,
    Webp,
    Gif,
    Pdf,
    Txt,
    Csv,
    Json,
    Docx,
    Xlsx,
    Pptx,
    Zip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormatKind {
    Image,
    Document,
    Archive,
    Text,
}

#[derive(Debug, Clone, Copy)]
pub struct FormatDescriptor {
    pub format: FileFormat,
    pub kind: FormatKind,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub content_type: &'static str,
    pub extensions: &'static [&'static str],
}

impl FormatDescriptor {
    pub fn is_image(self) -> bool {
        self.kind == FormatKind::Image
    }
}

const FORMATS: &[FormatDescriptor] = &[
    FormatDescriptor {
        format: FileFormat::Jpeg,
        kind: FormatKind::Image,
        name_zh: "JPEG 图片",
        name_en: "JPEG image",
        content_type: "image/jpeg",
        extensions: &["jpg", "jpeg"],
    },
    FormatDescriptor {
        format: FileFormat::Png,
        kind: FormatKind::Image,
        name_zh: "PNG 图片",
        name_en: "PNG image",
        content_type: "image/png",
        extensions: &["png"],
    },
    FormatDescriptor {
        format: FileFormat::Webp,
        kind: FormatKind::Image,
        name_zh: "WebP 图片",
        name_en: "WebP image",
        content_type: "image/webp",
        extensions: &["webp"],
    },
    FormatDescriptor {
        format: FileFormat::Gif,
        kind: FormatKind::Image,
        name_zh: "GIF 图片",
        name_en: "GIF image",
        content_type: "image/gif",
        extensions: &["gif"],
    },
    FormatDescriptor {
        format: FileFormat::Pdf,
        kind: FormatKind::Document,
        name_zh: "PDF 文档",
        name_en: "PDF document",
        content_type: "application/pdf",
        extensions: &["pdf"],
    },
    FormatDescriptor {
        format: FileFormat::Txt,
        kind: FormatKind::Text,
        name_zh: "纯文本",
        name_en: "Plain text",
        content_type: "text/plain",
        extensions: &["txt"],
    },
    FormatDescriptor {
        format: FileFormat::Csv,
        kind: FormatKind::Text,
        name_zh: "CSV 表格",
        name_en: "CSV table",
        content_type: "text/csv",
        extensions: &["csv"],
    },
    FormatDescriptor {
        format: FileFormat::Json,
        kind: FormatKind::Text,
        name_zh: "JSON 数据",
        name_en: "JSON data",
        content_type: "application/json",
        extensions: &["json"],
    },
    FormatDescriptor {
        format: FileFormat::Docx,
        kind: FormatKind::Document,
        name_zh: "Word 文档",
        name_en: "Word document",
        content_type: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        extensions: &["docx"],
    },
    FormatDescriptor {
        format: FileFormat::Xlsx,
        kind: FormatKind::Document,
        name_zh: "Excel 工作簿",
        name_en: "Excel workbook",
        content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        extensions: &["xlsx"],
    },
    FormatDescriptor {
        format: FileFormat::Pptx,
        kind: FormatKind::Document,
        name_zh: "PowerPoint 演示文稿",
        name_en: "PowerPoint presentation",
        content_type: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        extensions: &["pptx"],
    },
    FormatDescriptor {
        format: FileFormat::Zip,
        kind: FormatKind::Archive,
        name_zh: "ZIP 压缩包",
        name_en: "ZIP archive",
        content_type: "application/zip",
        extensions: &["zip"],
    },
];

impl FileFormat {
    pub const ALL: &'static [FileFormat] = &[
        FileFormat::Jpeg,
        FileFormat::Png,
        FileFormat::Webp,
        FileFormat::Gif,
        FileFormat::Pdf,
        FileFormat::Txt,
        FileFormat::Csv,
        FileFormat::Json,
        FileFormat::Docx,
        FileFormat::Xlsx,
        FileFormat::Pptx,
        FileFormat::Zip,
    ];

    pub fn descriptor(self) -> &'static FormatDescriptor {
        FORMATS
            .iter()
            .find(|descriptor| descriptor.format == self)
            .expect("every FileFormat has a descriptor")
    }

    pub fn from_extension(extension: &str) -> Option<Self> {
        let extension = extension
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        FORMATS
            .iter()
            .find(|descriptor| descriptor.extensions.contains(&extension.as_str()))
            .map(|descriptor| descriptor.format)
    }

    pub fn from_content_type(content_type: &str) -> Option<Self> {
        let content_type = content_type.trim();
        FORMATS
            .iter()
            .find(|descriptor| descriptor.content_type.eq_ignore_ascii_case(content_type))
            .map(|descriptor| descriptor.format)
    }

    pub fn is_image(self) -> bool {
        self.descriptor().is_image()
    }
}

pub fn format_catalog() -> &'static [FormatDescriptor] {
    FORMATS
}
