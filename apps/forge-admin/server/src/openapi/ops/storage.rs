//! OpenAPI route docs for host product surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::protected;

/// Storage plugin file routes.
pub fn document_storage_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/files",
            protected("listFiles", "List files", "ops", "storage.access")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/files/capabilities",
            protected(
                "storageCapabilities",
                "Storage driver capabilities (direct upload, etc.)",
                "ops",
                "storage.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/files",
            protected(
                "uploadFile",
                "Upload file (base64)",
                "ops",
                "storage.upload",
            )
            .json_request("FileUploadRequest")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/files/upload-url",
            protected(
                "createUploadUrl",
                "Create direct-upload intent and signed URL",
                "ops",
                "storage.upload",
            )
            .json_request("FileUploadUrlRequest")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/files/reaper",
            protected(
                "reaperExpiredIntents",
                "Purge expired upload intents",
                "ops",
                "storage.delete",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/files/{intent_id}/complete",
            protected(
                "completeUploadIntent",
                "Complete a direct-upload intent",
                "ops",
                "storage.upload",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/files/{id}/download",
            protected("downloadFile", "Download file", "ops", "storage.access"),
        )
        .operation(
            Method::DELETE,
            "/admin/files/{id}",
            protected("deleteFile", "Delete file", "ops", "storage.delete")
                .json_response("200", "OkEnvelope"),
        )
}
