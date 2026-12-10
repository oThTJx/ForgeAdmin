//! OpenAPI route docs for host product surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::{protected, public_op};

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
                "Storage provider capabilities and upload mode",
                "ops",
                "storage.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/files/upload-policy-settings",
            protected(
                "getUploadPolicySettings",
                "Read upload boundary, policies, formats, and management capability",
                "ops",
                "storage.policies.read",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/files/upload-boundary",
            protected(
                "updateUploadBoundary",
                "Update the global upload boundary",
                "ops",
                "storage.policies.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/files/upload-policies",
            protected(
                "listUploadPolicies",
                "List upload policies and their effective limits",
                "ops",
                "storage.policies.read",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/files/upload-policies",
            protected(
                "createUploadPolicy",
                "Create an upload policy",
                "ops",
                "storage.policies.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/files/upload-policies/{key}",
            protected(
                "updateUploadPolicy",
                "Update an upload policy",
                "ops",
                "storage.policies.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/files/upload-policies/{key}/disable",
            protected(
                "disableUploadPolicy",
                "Disable an upload policy",
                "ops",
                "storage.policies.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/files/upload-url",
            protected(
                "createUploadUrl",
                "Create a size-bounded upload intent and signed API-proxy URL",
                "ops",
                "storage.upload",
            )
            .json_request("FileUploadUrlRequest")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/files/upload",
            public_op(
                "uploadLocalObject",
                "Upload bytes through a signed local-storage URL",
                "ops",
            )
            .query_param("token", "Signed upload token")
            .response("204", "Uploaded"),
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
