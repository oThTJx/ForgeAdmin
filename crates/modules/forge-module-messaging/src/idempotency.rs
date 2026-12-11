//! Durable claim → commit → release idempotency keys (Task 6 fills the store).

/// Ledger fragment v6 — idempotency + opt-outs + suppression source/normalization.
pub const SCHEMA_SQL_V6: &str = r#"
CREATE TABLE IF NOT EXISTS messaging_idempotency (
    scope TEXT NOT NULL,
    key TEXT NOT NULL,
    subject_id TEXT NOT NULL DEFAULT '',
    payload_hash TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (scope, key)
);
CREATE TABLE IF NOT EXISTS messaging_optouts (
    user_id TEXT NOT NULL,
    channel TEXT NOT NULL,
    source TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, channel)
);
ALTER TABLE messaging_suppressions
    ADD COLUMN IF NOT EXISTS source TEXT NOT NULL DEFAULT 'admin';
DELETE FROM messaging_suppressions a USING messaging_suppressions b
WHERE a.channel = b.channel
  AND lower(a.address) = lower(b.address)
  AND (a.created_at < b.created_at OR (a.created_at = b.created_at AND a.id < b.id));
UPDATE messaging_suppressions
SET address = CASE
    WHEN channel = 'email' THEN lower(trim(address))
    WHEN channel = 'sms' THEN regexp_replace(address, '[^0-9+]', '', 'g')
    ELSE address
END;
DROP INDEX IF EXISTS messaging_suppressions_addr_idx;
CREATE UNIQUE INDEX IF NOT EXISTS messaging_suppressions_addr_idx
    ON messaging_suppressions (channel, address);
"#;

/// Ledger fragment v7 — backfill legacy campaign idempotency keys.
pub const SCHEMA_SQL_V7: &str = r#"
INSERT INTO messaging_idempotency (scope, key, subject_id, payload_hash, created_at)
SELECT 'campaign', idempotency_key, id, '', created_at
FROM messaging_campaigns
WHERE idempotency_key IS NOT NULL
ON CONFLICT DO NOTHING;
"#;
