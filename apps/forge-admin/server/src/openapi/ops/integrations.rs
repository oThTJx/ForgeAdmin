//! OpenAPI route docs for host product surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::protected;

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
            "/admin/integrations/verification-policies",
            protected(
                "listVerificationPolicies",
                "List channel verification policies",
                "integrations",
                "integrations.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/integrations/verification-policies/{channel}",
            protected(
                "putVerificationPolicy",
                "Update a channel verification policy",
                "integrations",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/integrations/test-messages",
            protected(
                "listVerificationTestMessages",
                "List masked test verification messages",
                "integrations",
                "integrations.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/integrations/test-messages/{id}/reveal",
            protected(
                "revealVerificationTestMessage",
                "Reveal a test verification code",
                "integrations",
                "integrations.verification_test.reveal",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/integration-applications",
            protected(
                "listIntegrationApplications",
                "List provider applications",
                "payments",
                "integrations.payment.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/integration-applications/{id}",
            protected(
                "putIntegrationApplication",
                "Upsert provider application",
                "payments",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/integration-merchant-credentials",
            protected(
                "listIntegrationMerchants",
                "List merchant credentials",
                "payments",
                "integrations.payment.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/integration-merchant-credentials/{id}",
            protected(
                "putIntegrationMerchant",
                "Upsert merchant credentials",
                "payments",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/integration-trust-keys",
            protected(
                "listIntegrationTrustKeys",
                "List provider trust keys",
                "payments",
                "integrations.payment.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/payment-bindings",
            protected(
                "listPaymentBindings",
                "List payment bindings",
                "payments",
                "payment.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/payment-bindings/{id}",
            protected(
                "putPaymentBinding",
                "Upsert payment binding",
                "payments",
                "payment.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/payment-methods",
            protected(
                "listPaymentMethods",
                "List payment methods",
                "payments",
                "payment.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/payment-methods/{id}",
            protected(
                "putPaymentMethod",
                "Upsert payment method",
                "payments",
                "payment.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/payment-attempts",
            protected(
                "listPaymentAttempts",
                "List payment attempts",
                "payments",
                "payment.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/payment-attempts/{id}",
            protected(
                "getPaymentAttempt",
                "Get one payment attempt",
                "payments",
                "payment.query",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/payment-attempts/{id}/reconcile",
            protected(
                "reconcilePaymentAttempt",
                "Reconcile a payment attempt with the provider",
                "payments",
                "payment.reconcile",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/payment-notifications",
            protected(
                "listPaymentNotifications",
                "List verified payment notifications",
                "payments",
                "payment.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/payment-notifications/{id}",
            protected(
                "getPaymentNotification",
                "Get one verified payment notification",
                "payments",
                "payment.query",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/payment-notifications/{id}/redrive",
            protected(
                "redrivePaymentNotification",
                "Enqueue settlement delivery again for an applied notification",
                "payments",
                "payment.notification.redrive",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/payment-refunds",
            protected(
                "listPaymentRefunds",
                "List payment refunds",
                "payments",
                "payment.access",
            )
            .json_response("200", "OkEnvelope"),
        )
}
