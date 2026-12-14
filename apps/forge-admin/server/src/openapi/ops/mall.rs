//! OpenAPI route docs for the commerce module (Admin + member storefront).

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::{protected, public_op};

use super::marketing::document_mall_marketing_routes;

/// Commerce Admin operations and C-end storefront APIs.
pub fn document_mall_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    let builder = document_mall_marketing_routes(builder);
    builder
        .operation(
            Method::GET,
            "/admin/mall/merchants",
            protected(
                "listMallMerchants",
                "List merchants visible to the operator",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/merchants",
            protected(
                "upsertMallMerchant",
                "Create or update a merchant",
                "commerce",
                "mall.merchant.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/member-levels",
            protected(
                "listMallMemberLevels",
                "List member levels",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/member-levels",
            protected(
                "upsertMallMemberLevel",
                "Create or update a member level",
                "commerce",
                "mall.member.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/member-accounts",
            protected(
                "listMallMemberAccounts",
                "List member accounts",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/member-accounts/{member_id}/ledger",
            protected(
                "mallMemberLedger",
                "Member points/growth ledger",
                "commerce",
                "mall.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/brands",
            protected("listMallBrands", "List brands", "commerce", "mall.access")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/brands",
            protected(
                "upsertMallBrand",
                "Create or update a brand",
                "commerce",
                "mall.product.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/freight-templates",
            protected(
                "listMallFreightTemplates",
                "List freight templates",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/freight-templates",
            protected(
                "upsertMallFreightTemplate",
                "Create or update a freight template",
                "commerce",
                "mall.product.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/categories",
            protected(
                "listMallCategories",
                "List product categories",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/categories",
            protected(
                "upsertMallCategory",
                "Create or update a product category",
                "commerce",
                "mall.product.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/products",
            protected(
                "listMallProducts",
                "List products with SKUs",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/products",
            protected(
                "upsertMallProduct",
                "Create or update a product and its SKUs",
                "commerce",
                "mall.product.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/products/{id}",
            protected(
                "getMallProduct",
                "Read a product with SKUs",
                "commerce",
                "mall.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/products/{id}/status",
            protected(
                "setMallProductStatus",
                "Publish, unpublish, or archive a product",
                "commerce",
                "mall.product.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/inventory/{sku_id}/adjust",
            protected(
                "adjustMallStock",
                "Adjust SKU stock and write an inventory ledger row",
                "commerce",
                "mall.inventory.adjust",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/orders",
            protected(
                "listMallOrders",
                "List orders with items and events",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/orders/{id}",
            protected(
                "getMallOrder",
                "Read an order with items, payments, shipments, and refunds",
                "commerce",
                "mall.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/orders/{id}/pay",
            protected(
                "payMallOrder",
                "Record an offline or external payment",
                "commerce",
                "mall.order.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/orders/{id}/ship",
            protected(
                "shipMallOrder",
                "Create a shipment for a paid order",
                "commerce",
                "mall.order.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/orders/{id}/deliver",
            protected(
                "deliverMallOrder",
                "Mark a shipped order delivered and completed",
                "commerce",
                "mall.order.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/orders/{id}/cancel",
            protected(
                "cancelMallOrder",
                "Cancel an unpaid order and release reservations",
                "commerce",
                "mall.order.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/orders/{id}/shipment-events",
            protected(
                "listMallShipmentEvents",
                "List logistics events for an order",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/orders/{id}/shipment-events",
            protected(
                "appendMallShipmentEvent",
                "Append a logistics event",
                "commerce",
                "mall.order.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/refunds",
            protected(
                "listMallRefunds",
                "List refund requests",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/refunds",
            protected(
                "createMallRefund",
                "Open a refund for a paid order",
                "commerce",
                "mall.refund.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/refunds/{id}/decide",
            protected(
                "decideMallRefund",
                "Approve or reject a refund request",
                "commerce",
                "mall.refund.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/merchants/{id}/balance",
            protected(
                "getMallMerchantBalance",
                "Read merchant balance and ledger",
                "commerce",
                "mall.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/settlements",
            protected(
                "listMallSettlements",
                "List merchant settlements",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/settlements",
            protected(
                "settleMallMerchant",
                "Settle a merchant ledger period",
                "commerce",
                "mall.settlement.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/coupons",
            protected("listMallCoupons", "List coupons", "commerce", "mall.access")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/coupons",
            protected(
                "upsertMallCoupon",
                "Create or update a coupon",
                "commerce",
                "mall.promotion.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/reviews",
            protected("listMallReviews", "List reviews", "commerce", "mall.access")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/reviews/{id}/moderate",
            protected(
                "moderateMallReview",
                "Approve or reject a review",
                "commerce",
                "mall.review.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/reports/sales",
            protected(
                "mallSalesReport",
                "Daily sales by merchant",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/flash-sales",
            protected(
                "listMallFlashSales",
                "List flash sales",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/flash-sales",
            protected(
                "upsertMallFlashSale",
                "Create or update a flash sale",
                "commerce",
                "mall.promotion.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/full-reductions",
            protected(
                "listMallFullReductions",
                "List full-reduction rules",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/full-reductions",
            protected(
                "upsertMallFullReduction",
                "Create or update a full-reduction rule",
                "commerce",
                "mall.promotion.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/returns",
            protected(
                "listMallReturns",
                "List return requests",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/returns/{id}/decide",
            protected(
                "decideMallReturn",
                "Approve, receive, or inspect a return",
                "commerce",
                "mall.refund.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/mall/invoices",
            protected(
                "listMallInvoices",
                "List invoice requests",
                "commerce",
                "mall.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/mall/invoices/{id}/decide",
            protected(
                "decideMallInvoice",
                "Issue or reject an invoice request",
                "commerce",
                "mall.invoice.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/categories",
            public_op("memberMallCategories", "Storefront categories", "commerce")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/products",
            public_op(
                "memberMallProducts",
                "On-sale storefront products",
                "commerce",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/products/{id}",
            public_op("memberMallProduct", "Storefront product detail", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/orders",
            public_op("memberMallOrders", "Current member orders", "commerce")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/orders",
            public_op(
                "memberMallCheckout",
                "Place a checkout split by merchant",
                "commerce",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/orders/{id}",
            public_op("memberMallOrder", "Current member order detail", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/orders/{id}/shipment-events",
            public_op(
                "memberMallShipmentEvents",
                "Order logistics events",
                "commerce",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/orders/{id}/cancel",
            public_op("memberMallCancel", "Cancel an unpaid order", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/orders/from-cart",
            public_op(
                "memberMallCheckoutCart",
                "Place an order from selected cart items",
                "commerce",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/refunds",
            public_op("memberMallRefund", "Request an order refund", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/flash-sales",
            public_op("memberMallFlashSales", "Active flash sales", "commerce")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/account",
            public_op(
                "memberMallAccount",
                "Member level/points account",
                "commerce",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/account/signin",
            public_op("memberMallSignin", "Daily sign-in", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/account/ledger",
            public_op(
                "memberMallAccountLedger",
                "Member points/growth ledger",
                "commerce",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/cart",
            public_op("memberMallCart", "Current member cart", "commerce")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/cart/items",
            public_op("memberMallCartAdd", "Add or update a cart item", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/cart/items/{sku_id}/select",
            public_op("memberMallCartSelect", "Select a cart item", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/mall/cart/items/{sku_id}",
            public_op("memberMallCartRemove", "Remove a cart item", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/coupons",
            public_op("memberMallCoupons", "Member coupon claims", "commerce")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/coupons/claim",
            public_op("memberMallCouponClaim", "Claim a coupon", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/products/{id}/reviews",
            public_op(
                "memberMallProductReviews",
                "Approved product reviews",
                "commerce",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/reviews",
            public_op(
                "memberMallCreateReview",
                "Review a completed order item",
                "commerce",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/invoices",
            public_op("memberMallInvoices", "Member invoice requests", "commerce")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/invoices",
            public_op("memberMallInvoiceRequest", "Request an invoice", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/mall/returns",
            public_op("memberMallReturns", "Member return requests", "commerce")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/mall/returns",
            public_op("memberMallReturnRequest", "Request a return", "commerce")
                .json_response("200", "RecordEnvelope"),
        )
}
