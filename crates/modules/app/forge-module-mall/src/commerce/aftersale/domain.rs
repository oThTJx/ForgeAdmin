//! Aftersale rules: refundable amounts, payment status, returns.
//!
//! Pure functions only — both `pg` and `memory` adapters call these so the
//! refund ceiling and state transitions cannot drift apart (STANDARDS §2.7, I2/I4).

use crate::commerce::Money;

pub const PAYMENT_PARTIALLY_REFUNDED: &str = "partially_refunded";
pub const PAYMENT_REFUNDED: &str = "refunded";

pub const RETURN_REQUESTED: &str = "requested";
pub const RETURN_APPROVED: &str = "approved";
pub const RETURN_RECEIVED: &str = "received";
pub const RETURN_INSPECTED: &str = "inspected";
pub const RETURN_REJECTED: &str = "rejected";

pub fn remaining_refundable(paid_cents: Money, refunded_cents: Money) -> Money {
    (paid_cents - refunded_cents).max(0)
}

pub fn refundable_quantity(quantity: i32, refunded_quantity: i32) -> i32 {
    (quantity - refunded_quantity).max(0)
}

/// Refund ceiling for one order line, proportional to quantity and including tax.
pub fn item_refund_cap_cents(
    item_total_cents: Money,
    item_tax_cents: Money,
    item_quantity: i32,
    refund_quantity: i32,
) -> Money {
    if item_quantity <= 0 || refund_quantity <= 0 {
        return 0;
    }
    item_total_cents
        .saturating_add(item_tax_cents)
        .saturating_mul(refund_quantity as i64)
        / item_quantity as i64
}

pub fn payment_status_after_refund(paid_cents: Money, refunded_cents: Money) -> &'static str {
    if refunded_cents >= paid_cents {
        PAYMENT_REFUNDED
    } else {
        PAYMENT_PARTIALLY_REFUNDED
    }
}

/// An unshipped order is cancelled once every line is fully refunded.
pub fn cancel_order_after_refund(shipped: bool, all_items_refunded: bool) -> bool {
    !shipped && all_items_refunded
}

/// Share of the still-held commission that must be returned with this refund.
pub fn commission_reversal(
    remaining_commission: Money,
    refund_amount_cents: Money,
    remaining_paid_cents: Money,
) -> Money {
    if remaining_paid_cents <= 0 {
        return 0;
    }
    remaining_commission.saturating_mul(refund_amount_cents) / remaining_paid_cents
}

pub fn returns_require_paid_order(order_status: &str) -> bool {
    matches!(order_status, "paid" | "shipped" | "completed")
}

pub fn return_quantity_remaining(ordered_quantity: i32, already_requested: i64) -> i64 {
    ordered_quantity as i64 - already_requested
}

pub fn valid_return_transition(from: &str, to: &str) -> bool {
    matches!(
        (from, to),
        (RETURN_REQUESTED, RETURN_APPROVED)
            | (RETURN_REQUESTED, RETURN_REJECTED)
            | (RETURN_APPROVED, RETURN_RECEIVED)
            | (RETURN_RECEIVED, RETURN_INSPECTED)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refundable_amount_and_quantity_never_go_negative() {
        assert_eq!(remaining_refundable(2000, 500), 1500);
        assert_eq!(remaining_refundable(500, 500), 0);
        assert_eq!(remaining_refundable(500, 800), 0);
        assert_eq!(refundable_quantity(3, 1), 2);
        assert_eq!(refundable_quantity(1, 1), 0);
    }

    #[test]
    fn item_cap_includes_proportional_tax() {
        assert_eq!(item_refund_cap_cents(2000, 260, 2, 1), 1130);
        assert_eq!(item_refund_cap_cents(2000, 0, 2, 2), 2000);
        assert_eq!(item_refund_cap_cents(2000, 260, 0, 1), 0);
    }

    #[test]
    fn payment_status_follows_refunded_total() {
        assert_eq!(
            payment_status_after_refund(2000, 500),
            PAYMENT_PARTIALLY_REFUNDED
        );
        assert_eq!(payment_status_after_refund(2000, 2000), PAYMENT_REFUNDED);
        assert_eq!(payment_status_after_refund(2000, 2500), PAYMENT_REFUNDED);
    }

    #[test]
    fn only_unshipped_fully_refunded_orders_are_cancelled() {
        assert!(cancel_order_after_refund(false, true));
        assert!(!cancel_order_after_refund(true, true));
        assert!(!cancel_order_after_refund(false, false));
    }

    #[test]
    fn commission_reversal_is_proportional() {
        assert_eq!(commission_reversal(250, 500, 2000), 62);
        assert_eq!(commission_reversal(250, 500, 0), 0);
    }

    #[test]
    fn returns_need_a_paid_order_and_valid_transitions() {
        assert!(returns_require_paid_order("paid"));
        assert!(returns_require_paid_order("shipped"));
        assert!(returns_require_paid_order("completed"));
        assert!(!returns_require_paid_order("pending_payment"));
        assert_eq!(return_quantity_remaining(3, 1), 2);
        assert!(valid_return_transition("requested", "approved"));
        assert!(valid_return_transition("approved", "received"));
        assert!(valid_return_transition("received", "inspected"));
        assert!(valid_return_transition("requested", "rejected"));
        assert!(!valid_return_transition("approved", "inspected"));
        assert!(!valid_return_transition("rejected", "approved"));
    }
}
