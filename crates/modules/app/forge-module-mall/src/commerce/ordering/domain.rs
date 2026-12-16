//! Commerce ordering rules: pricing, discounts, shipping and order states.
//!
//! Pure functions only — no I/O, no storage. Both `pg` and `memory` adapters
//! call these so a rule change lands in one place (STANDARDS §2.7, I2).

use std::collections::BTreeMap;

use crate::commerce::*;

pub const STATUS_PENDING_PAYMENT: &str = "pending_payment";
pub const STATUS_PAID: &str = "paid";
pub const STATUS_SHIPPED: &str = "shipped";
pub const STATUS_COMPLETED: &str = "completed";
pub const STATUS_CANCELLED: &str = "cancelled";

pub fn can_mark_paid(status: &str) -> bool {
    status == STATUS_PENDING_PAYMENT
}

pub fn can_ship(status: &str) -> bool {
    status == STATUS_PAID
}

pub fn can_deliver(status: &str) -> bool {
    status == STATUS_SHIPPED
}

pub fn can_cancel(status: &str) -> bool {
    status == STATUS_PENDING_PAYMENT
}

/// Tax for one order line, in basis points (1/100 of a percent).
pub fn line_tax(line_total_cents: i64, tax_bps: i32) -> i64 {
    line_total_cents.saturating_mul(tax_bps as i64) / 10_000
}

/// Member-level discount over the whole subtotal, never above the subtotal.
pub fn member_discount_total(subtotal_cents: i64, discount_bps: i32) -> i64 {
    (subtotal_cents.saturating_mul(discount_bps as i64) / 10_000).clamp(0, subtotal_cents)
}

/// Split an amount across merchants proportionally to their group totals.
/// The last merchant absorbs the rounding remainder.
pub fn allocate_across(
    group_totals: &BTreeMap<String, i64>,
    amount: i64,
) -> BTreeMap<String, i64> {
    let mut out = BTreeMap::new();
    if amount <= 0 || group_totals.is_empty() {
        return out;
    }
    let subtotal: i64 = group_totals.values().sum();
    if subtotal <= 0 {
        return out;
    }
    let last = group_totals.len() - 1;
    let mut allocated = 0i64;
    for (index, (merchant, group_total)) in group_totals.iter().enumerate() {
        let share = if index == last {
            amount - allocated
        } else {
            amount.saturating_mul(*group_total) / subtotal
        };
        allocated += share;
        out.insert(merchant.clone(), share);
    }
    out
}

/// Points the buyer may spend: requested, capped by balance and remaining amount.
pub fn points_used(requested: i64, available: i64, remaining_after_other_discounts: i64) -> i64 {
    requested
        .max(0)
        .min(available)
        .min(remaining_after_other_discounts.max(0))
}

/// Best full-reduction for one merchant group, never above the group total.
pub fn best_full_reduction(group_total: i64, reductions: &[FullReduction]) -> Option<i64> {
    reductions
        .iter()
        .filter(|row| row.threshold_cents <= group_total)
        .max_by_key(|row| row.discount_cents)
        .map(|row| row.discount_cents.min(group_total))
}

pub fn shipping_cents(base: i64, free_over: i64, group_total: i64, free_shipping: bool) -> i64 {
    if free_shipping || base == 0 || (free_over > 0 && group_total >= free_over) {
        0
    } else {
        base
    }
}

/// Clamp each discount against what is left after the previous ones.
/// Returns `(discount, member_discount, points_discount)`.
pub fn clamp_discounts(
    total: i64,
    raw_discount: i64,
    raw_member: i64,
    raw_points: i64,
) -> (i64, i64, i64) {
    let points = raw_points.min(total);
    let member = raw_member.min(total - points);
    let discount = raw_discount.min(total - points - member);
    (discount, member, points)
}

pub fn payable_cents(
    total: i64,
    discount: i64,
    member_discount: i64,
    points_discount: i64,
    tax: i64,
    shipping: i64,
) -> i64 {
    total - discount - member_discount - points_discount + tax + shipping
}

/// Merchant commission on a paid amount, in basis points.
pub fn commission_fee(amount_cents: i64, commission_bps: i32) -> i64 {
    amount_cents.saturating_mul(commission_bps as i64) / 10_000
}

/// Membership points earned by payment: one point per 100 cents.
pub fn points_earned(amount_cents: i64) -> i64 {
    amount_cents / 100
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(merchant: &str, total: i64) -> (String, i64) {
        (merchant.to_string(), total)
    }

    #[test]
    fn tax_and_member_discount_follow_basis_points() {
        assert_eq!(line_tax(2000, 1300), 260);
        assert_eq!(member_discount_total(2000, 500), 100);
        assert_eq!(member_discount_total(1, 10_000), 1);
        assert_eq!(member_discount_total(0, 500), 0);
    }

    #[test]
    fn allocation_gives_remainder_to_last_merchant() {
        let totals: BTreeMap<_, _> = [group("a", 1000), group("b", 2000), group("c", 3)]
            .into_iter()
            .collect();
        let split = allocate_across(&totals, 100);
        assert_eq!(split.values().sum::<i64>(), 100);
        assert_eq!(split["a"], 33);
        assert_eq!(split["b"], 66);
        assert_eq!(split["c"], 1);
        assert!(allocate_across(&totals, 0).is_empty());
    }

    #[test]
    fn points_are_capped_by_balance_and_remaining() {
        assert_eq!(points_used(500, 300, 1000), 300);
        assert_eq!(points_used(500, 1000, 200), 200);
        assert_eq!(points_used(-5, 1000, 1000), 0);
    }

    #[test]
    fn full_reduction_picks_best_threshold_only_when_reached() {
        let reductions = vec![
            FullReduction {
                id: "r1".into(),
                name: "50 over 500".into(),
                threshold_cents: 500,
                discount_cents: 50,
                currency: "CNY".into(),
                starts_at_unix_ms: 0,
                ends_at_unix_ms: 0,
                status: "active".into(),
                tenant_id: None,
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            },
            FullReduction {
                id: "r2".into(),
                name: "200 over 1500".into(),
                threshold_cents: 1500,
                discount_cents: 200,
                currency: "CNY".into(),
                starts_at_unix_ms: 0,
                ends_at_unix_ms: 0,
                status: "active".into(),
                tenant_id: None,
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            },
        ];
        assert_eq!(best_full_reduction(400, &reductions), None);
        assert_eq!(best_full_reduction(600, &reductions), Some(50));
        assert_eq!(best_full_reduction(2000, &reductions), Some(200));
        assert_eq!(best_full_reduction(80, &reductions), None);
    }

    #[test]
    fn shipping_is_free_when_promoted_or_threshold_reached() {
        assert_eq!(shipping_cents(1200, 5000, 6000, false), 0);
        assert_eq!(shipping_cents(1200, 5000, 4000, false), 1200);
        assert_eq!(shipping_cents(1200, 0, 4000, false), 1200);
        assert_eq!(shipping_cents(1200, 5000, 4000, true), 0);
        assert_eq!(shipping_cents(0, 5000, 4000, false), 0);
    }

    #[test]
    fn discounts_clamp_and_payable_adds_tax_and_shipping() {
        let (discount, member, points) = clamp_discounts(1000, 300, 800, 900);
        assert_eq!((discount, member, points), (0, 100, 900));
        assert_eq!(payable_cents(1000, 100, 50, 200, 30, 1200), 1880);
    }

    #[test]
    fn commission_and_points_follow_paid_amount() {
        assert_eq!(commission_fee(10_000, 250), 250);
        assert_eq!(points_earned(2050), 20);
        assert_eq!(points_earned(99), 0);
    }

    #[test]
    fn order_state_predicates() {
        assert!(can_mark_paid(STATUS_PENDING_PAYMENT));
        assert!(can_cancel(STATUS_PENDING_PAYMENT));
        assert!(can_ship(STATUS_PAID));
        assert!(can_deliver(STATUS_SHIPPED));
        assert!(!can_cancel(STATUS_PAID));
        assert!(!can_ship(STATUS_SHIPPED));
        assert!(!can_deliver(STATUS_PAID));
    }
}
