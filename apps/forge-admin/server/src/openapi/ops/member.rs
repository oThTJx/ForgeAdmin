//! OpenAPI route docs for host product surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::{protected, public_op};

/// C-end member auth + Admin member list.
pub fn document_member_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/member/auth/me",
            public_op("memberMe", "Current member profile", "member-auth")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/logout",
            public_op("memberLogout", "Member logout", "member-auth")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/profile",
            public_op(
                "memberUpdateProfile",
                "Update member profile",
                "member-auth",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/verification/send",
            public_op(
                "memberVerificationSend",
                "Send an email or SMS verification code",
                "member-auth",
            )
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/verification/login",
            public_op(
                "memberVerificationLogin",
                "Log in with an email or SMS verification code",
                "member-auth",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/verification/bind",
            public_op(
                "memberVerificationBind",
                "Bind an email or mobile identity",
                "member-auth",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/wechat/mnp/login",
            public_op(
                "memberWechatMnpLogin",
                "WeChat mini-program login",
                "member-auth",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/wechat/oa/login",
            public_op(
                "memberWechatOaLogin",
                "WeChat official-account / H5 login",
                "member-auth",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/oauth/{provider}/start",
            public_op(
                "memberOAuthStart",
                "Start member OAuth / OIDC login",
                "member-auth",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/oauth/{provider}/callback",
            public_op(
                "memberOAuthCallback",
                "Complete member OAuth / OIDC login",
                "member-auth",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/members",
            protected("listMembers", "List members", "member", "member.read")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/members/{id}",
            protected("getMember", "Get member", "member", "member.read")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/members/{id}/disable",
            protected("disableMember", "Disable member", "member", "member.update")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/members/{id}/enable",
            protected("enableMember", "Enable member", "member", "member.update")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/members/{id}/test-only",
            protected(
                "setMemberTestOnly",
                "Set test-only member status",
                "member",
                "member.update",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/members/{id}/revoke-sessions",
            protected(
                "revokeMemberSessions",
                "Revoke member sessions",
                "member",
                "member.update",
            )
            .json_response("200", "OkEnvelope"),
        )
}
