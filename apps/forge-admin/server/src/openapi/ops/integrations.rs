//! OpenAPI route docs for host product surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::{protected, public_op};

/// Integrations vault Admin routes.
pub fn document_integrations_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/integrations",
            protected(
                "listIntegrations",
                "List integration providers",
                "integrations",
                "integrations.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/integrations/{provider_key}",
            protected(
                "getIntegration",
                "Get one integration provider",
                "integrations",
                "integrations.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/integrations/{provider_key}",
            protected(
                "putIntegration",
                "Upsert integration provider",
                "integrations",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/integrations/{provider_key}/disable",
            protected(
                "disableIntegration",
                "Disable integration provider",
                "integrations",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/integrations/{provider_key}/test",
            protected(
                "testIntegration",
                "Probe integration provider",
                "integrations",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/payment-events",
            protected(
                "listPaymentEvents",
                "List payment webhook settlement events",
                "payments",
                "integrations.payment.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/payment-events/{provider}/{event_id}",
            protected(
                "getPaymentEvent",
                "Get one payment webhook event",
                "payments",
                "integrations.payment.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/payment-events/{provider}/{event_id}/redrive",
            protected(
                "redrivePaymentEvent",
                "Re-enqueue settlement for a failed payment event",
                "payments",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/webhooks/payment/wechat_pay",
            public_op(
                "paymentWebhookWechat",
                "WeChat Pay notify webhook",
                "payments",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/webhooks/payment/alipay",
            public_op("paymentWebhookAlipay", "Alipay notify webhook", "payments")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/webhooks/payment/{provider}",
            public_op("paymentWebhookInfo", "Payment webhook info", "payments")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/payments/intent",
            public_op(
                "memberPaymentIntent",
                "Create C-end payment intent (dry-run by default)",
                "payments",
            )
            .json_response("200", "OkEnvelope"),
        )
}
