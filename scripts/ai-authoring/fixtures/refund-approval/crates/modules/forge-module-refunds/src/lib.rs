//! Fixture stub: refund approval as a Command capability (no CRUD Admin resource).

pub const MODULE_ID: &str = "forge.module.refunds";

pub fn capability_note() -> &'static str {
    "CapabilityBinding Command refunds.approve; EffectClass::Destructive; IdempotencyClass::Required"
}
