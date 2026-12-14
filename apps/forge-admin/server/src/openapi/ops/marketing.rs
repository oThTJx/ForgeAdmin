//! OpenAPI route docs for group-buy, bargain and points-mall surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::{protected, public_op};

pub(super) fn document_mall_marketing_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/mall/group-activities",
            protected(
                "listMallGroupActivities",
                "List group-buy activities",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/group-activities",
            protected(
                "upsertMallGroupActivity",
                "Create or update a group-buy activity",
                "commerce",
                "mall.promotion.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/group-records",
            protected(
                "listMallGroupRecords",
                "List group-buy records",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/bargain-activities",
            protected(
                "listMallBargainActivities",
                "List bargain activities",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/bargain-activities",
            protected(
                "upsertMallBargainActivity",
                "Create or update a bargain activity",
                "commerce",
                "mall.promotion.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/bargain-records",
            protected(
                "listMallBargainRecords",
                "List bargain records",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/points-activities",
            protected(
                "listMallPointsActivities",
                "List points-mall activities",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/points-activities",
            protected(
                "upsertMallPointsActivity",
                "Create or update a points-mall activity",
                "commerce",
                "mall.promotion.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/group-activities",
            public_op(
                "memberMallGroupActivities",
                "Active group-buy activities",
                "commerce",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/group-activities/{id}/start",
            public_op("memberMallStartGroup", "Start a group purchase", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/group-records",
            public_op("memberMallGroupRecords", "My group records", "commerce")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/group-records/{id}",
            public_op("memberMallGroupRecord", "Group record detail", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/group-records/{id}/join",
            public_op("memberMallJoinGroup", "Join a group purchase", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/group-records/{id}/order",
            public_op(
                "memberMallGroupOrder",
                "Place an order for a successful group",
                "commerce",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/bargain-activities",
            public_op(
                "memberMallBargainActivities",
                "Active bargain activities",
                "commerce",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/bargain-activities/{id}/start",
            public_op("memberMallStartBargain", "Start a bargain", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/bargain-records",
            public_op("memberMallBargainRecords", "My bargain records", "commerce")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/bargain-records/{id}",
            public_op(
                "memberMallBargainRecord",
                "Bargain record detail",
                "commerce",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/bargain-records/{id}/help",
            public_op("memberMallHelpBargain", "Help a bargain", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/bargain-records/{id}/order",
            public_op(
                "memberMallBargainOrder",
                "Place an order for a successful bargain",
                "commerce",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/points-activities",
            public_op(
                "memberMallPointsActivities",
                "Points-mall activities",
                "commerce",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/points-activities/{id}/redeem",
            public_op("memberMallRedeemPoints", "Redeem a points item", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
}
