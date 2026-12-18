//! OpenAPI route docs for host product surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::{protected, public_op};

/// Messaging inbox / campaign / delivery routes (core module).
pub fn document_messaging_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/messaging/inbox",
            protected(
                "listMessagingInbox",
                "List messaging inbox",
                "messaging",
                "messaging.inbox.read",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/inbox/read",
            protected(
                "markMessagingInboxRead",
                "Mark messaging inbox read",
                "messaging",
                "messaging.inbox.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/inbox/unread",
            protected(
                "markMessagingInboxUnread",
                "Mark messaging inbox unread",
                "messaging",
                "messaging.inbox.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/inbox/assign",
            protected(
                "assignMessagingInbox",
                "Assign messaging inbox items",
                "messaging",
                "messaging.inbox.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/inbox/read-all",
            protected(
                "markMessagingInboxReadAll",
                "Mark all messaging inbox read",
                "messaging",
                "messaging.inbox.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/inbox/delete",
            protected(
                "deleteMessagingInbox",
                "Delete messaging inbox items",
                "messaging",
                "messaging.inbox.manage",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/inbox/clear-read",
            protected(
                "clearReadMessagingInbox",
                "Delete read messaging inbox items",
                "messaging",
                "messaging.inbox.manage",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/messaging/channels",
            protected(
                "listMessagingChannels",
                "List messaging channel capabilities",
                "messaging",
                "messaging.campaign.read",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/messaging/suppressions",
            protected(
                "listMessagingSuppressions",
                "List messaging suppressions",
                "messaging",
                "messaging.suppression.manage",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/suppressions",
            protected(
                "createMessagingSuppression",
                "Create messaging suppression",
                "messaging",
                "messaging.suppression.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/suppressions/{id}/delete",
            protected(
                "deleteMessagingSuppression",
                "Delete messaging suppression",
                "messaging",
                "messaging.suppression.manage",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/messaging/campaigns",
            protected(
                "listMessagingCampaigns",
                "List messaging campaigns",
                "messaging",
                "messaging.campaign.read",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/campaigns",
            protected(
                "saveMessagingCampaignDraft",
                "Save messaging campaign draft",
                "messaging",
                "messaging.campaign.create",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/messaging/campaigns/{id}",
            protected(
                "getMessagingCampaign",
                "Get messaging campaign",
                "messaging",
                "messaging.campaign.read",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/campaigns/preview",
            protected(
                "previewMessagingCampaign",
                "Preview messaging campaign audience",
                "messaging",
                "messaging.campaign.create",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/campaigns/send",
            protected(
                "sendMessagingCampaign",
                "Send messaging campaign",
                "messaging",
                "messaging.campaign.send",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/campaigns/{id}/cancel",
            protected(
                "cancelMessagingCampaign",
                "Cancel messaging campaign",
                "messaging",
                "messaging.campaign.send",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/campaigns/{id}/retry-failed",
            protected(
                "retryMessagingCampaignFailed",
                "Re-queue failed campaign deliveries",
                "messaging",
                "messaging.campaign.send",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/messaging/deliveries",
            protected(
                "listMessagingDeliveries",
                "List messaging deliveries",
                "messaging",
                "messaging.delivery.read",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/deliveries/retry",
            protected(
                "retryMessagingDeliveries",
                "Re-queue selected failed deliveries",
                "messaging",
                "messaging.campaign.send",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/messaging/deliveries/export",
            protected(
                "exportMessagingDeliveries",
                "Export messaging deliveries CSV",
                "messaging",
                "messaging.delivery.read",
            ),
        )
        .operation(
            Method::POST,
            "/admin/messaging/notify",
            protected(
                "notifyMessagingUser",
                "Notify a single user",
                "messaging",
                "messaging.campaign.send",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/messaging/unsubscribe",
            public_op(
                "unsubscribeConfirmPage",
                "Show marketing unsubscribe confirmation (no write)",
                "messaging",
            )
            .response("200", "HTML confirmation form (no write)"),
        )
        .operation(
            Method::POST,
            "/messaging/unsubscribe",
            public_op(
                "unsubscribeConfirm",
                "Record marketing opt-out (RFC 8058)",
                "messaging",
            )
            .response("200", "text/plain ok"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/templates/{id}/preview",
            protected(
                "previewMessagingTemplate",
                "Preview a messaging template",
                "messaging",
                "messaging.template.read",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/templates/{id}/test-send",
            protected(
                "testSendMessagingTemplate",
                "Test-send a messaging template",
                "messaging",
                "messaging.template.test_send",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/optouts/{user_id}/{channel}/revoke",
            protected(
                "revokeMessagingOptout",
                "Revoke a messaging opt-out",
                "messaging",
                "messaging.optout.manage",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/messaging-business/config",
            protected(
                "listMessagingBusinessConfig",
                "List business messaging channel configs",
                "messaging_business",
                "messaging.business.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/messaging-business/config",
            protected(
                "upsertMessagingBusinessConfig",
                "Upsert a business messaging channel config",
                "messaging_business",
                "messaging.business.manage",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/messaging-business/config/{kind}/{provider_key}",
            protected(
                "deleteMessagingBusinessConfig",
                "Delete a business messaging channel config",
                "messaging_business",
                "messaging.business.manage",
            )
            .json_response("200", "OkEnvelope"),
        )
}
