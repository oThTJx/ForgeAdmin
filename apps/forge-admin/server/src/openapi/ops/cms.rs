//! OpenAPI route docs for content pages, banners and announcements.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::{protected, public_op};

pub fn document_cms_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/cms/content",
            protected("listCmsContent", "List content", "content", "cms.access")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/cms/content",
            protected(
                "upsertCmsContent",
                "Create or update content",
                "content",
                "cms.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/cms/content/{id}/status",
            protected(
                "setCmsContentStatus",
                "Publish or archive content",
                "content",
                "cms.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/cms/content/{id}",
            protected(
                "deleteCmsContent",
                "Delete content",
                "content",
                "cms.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/content/{kind}",
            public_op(
                "publicCmsList",
                "Published global content by kind",
                "content",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/content/{kind}/{slug}",
            public_op(
                "publicCmsGet",
                "Published global content by slug",
                "content",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/member/content/{kind}",
            public_op(
                "memberCmsList",
                "Published tenant content by kind",
                "content",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/member/content/{kind}/{slug}",
            public_op(
                "memberCmsGet",
                "Published tenant content by slug",
                "content",
            )
            .json_response("200", "RecordEnvelope"),
        )
}
