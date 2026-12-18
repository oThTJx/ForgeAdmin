//! OpenAPI docs for four-eyes approvals (W6 Task 51).

use forge_web_axum::OpenApiBuilder;
use http::Method;

use super::common::protected;

pub fn document_approval_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::POST,
            "/admin/approvals",
            protected(
                "requestApproval",
                "Request a second-opinion approval for a high-risk action",
                "system",
                "approval.request",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/approvals/{id}/approve",
            protected(
                "approveApproval",
                "Approve a pending request (never the requester)",
                "system",
                "approval.approve",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/approvals/{id}/reject",
            protected(
                "rejectApproval",
                "Reject a pending request",
                "system",
                "approval.reject",
            )
            .json_response("200", "RecordEnvelope"),
        )
}
