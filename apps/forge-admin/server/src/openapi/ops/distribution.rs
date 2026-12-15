//! OpenAPI docs for the member distribution network.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::{protected, public_op};

pub fn document_distribution_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/distribution/rule",
            protected(
                "getDistributionRule",
                "Read distribution rule",
                "distribution",
                "distribution.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/distribution/rule",
            protected(
                "upsertDistributionRule",
                "Update distribution rule",
                "distribution",
                "distribution.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/distribution/distributors",
            protected(
                "listDistributors",
                "List distributors",
                "distribution",
                "distribution.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/distribution/commissions",
            protected(
                "listDistributionCommissions",
                "List commissions",
                "distribution",
                "distribution.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/distribution/withdrawals",
            protected(
                "listDistributionWithdrawals",
                "List withdrawals",
                "distribution",
                "distribution.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/distribution/withdrawals/{id}/decide",
            protected(
                "decideDistributionWithdrawal",
                "Approve or reject a withdrawal",
                "distribution",
                "distribution.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/distribution/withdrawals/{id}/pay",
            protected(
                "payDistributionWithdrawal",
                "Mark a withdrawal paid",
                "distribution",
                "distribution.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/member/distribution",
            public_op(
                "memberDistributionOverview",
                "Member distribution overview",
                "distribution",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/distribution/join",
            public_op(
                "memberDistributionJoin",
                "Join distribution program",
                "distribution",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/distribution/bind",
            public_op(
                "memberDistributionBind",
                "Bind an inviter by invite code",
                "distribution",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/member/distribution/team",
            public_op(
                "memberDistributionTeam",
                "Member distribution team",
                "distribution",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/member/distribution/commissions",
            public_op(
                "memberDistributionCommissions",
                "Member commission records",
                "distribution",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/member/distribution/ledger",
            public_op(
                "memberDistributionLedger",
                "Member commission ledger",
                "distribution",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/member/distribution/withdrawals",
            public_op(
                "memberDistributionWithdrawals",
                "Member withdrawals",
                "distribution",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/distribution/withdrawals",
            public_op(
                "memberDistributionWithdraw",
                "Request a withdrawal",
                "distribution",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/distribution/catalog",
            protected(
                "listDistributionCatalog",
                "List distribution catalog rules",
                "distribution",
                "distribution.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/distribution/catalog",
            protected(
                "upsertDistributionCatalog",
                "Create or update a catalog rule",
                "distribution",
                "distribution.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/distribution/catalog",
            protected(
                "deleteDistributionCatalog",
                "Delete a catalog rule",
                "distribution",
                "distribution.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/distribution/levels",
            protected(
                "listDistributionLevels",
                "List distributor levels",
                "distribution",
                "distribution.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/distribution/levels",
            protected(
                "upsertDistributionLevel",
                "Create or update a distributor level",
                "distribution",
                "distribution.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/distribution/levels/{id}",
            protected(
                "deleteDistributionLevel",
                "Delete a distributor level",
                "distribution",
                "distribution.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/distribution/distributors/{member_id}/level",
            protected(
                "setDistributorLevel",
                "Set a distributor level manually",
                "distribution",
                "distribution.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/distribution/distributors/{member_id}/level/auto",
            protected(
                "clearDistributorLevelLock",
                "Return a distributor to the default level",
                "distribution",
                "distribution.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/distribution/distributors/{member_id}/level/reevaluate",
            protected(
                "reevaluateDistributorLevel",
                "Re-evaluate a distributor level",
                "distribution",
                "distribution.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/distribution/region-agents",
            protected(
                "listRegionAgents",
                "List regional agents",
                "distribution",
                "distribution.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/distribution/region-agents",
            protected(
                "upsertRegionAgent",
                "Create or update a regional agent",
                "distribution",
                "distribution.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/distribution/region-agents",
            protected(
                "deleteRegionAgent",
                "Delete a regional agent",
                "distribution",
                "distribution.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
}
