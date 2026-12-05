//! Idempotent event consumer stub (fixture only).

pub fn handler_note() -> &'static str {
    "dedupe by event_id; at-least-once safe; no Admin metadata"
}
