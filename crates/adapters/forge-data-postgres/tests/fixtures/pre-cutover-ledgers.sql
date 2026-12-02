-- Fixture: pre-cutover host + plugin ledgers for cutover tests.
CREATE TABLE IF NOT EXISTS forge_migrations (
    version BIGINT PRIMARY KEY,
    name TEXT NOT NULL,
    checksum BYTEA,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS forge_plugin_migrations (
    plugin_id TEXT NOT NULL,
    version BIGINT NOT NULL,
    name TEXT NOT NULL,
    checksum BYTEA,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (plugin_id, version)
);

INSERT INTO forge_migrations (version, name, checksum)
VALUES
  (1, 'init', decode(repeat('11', 32), 'hex')),
  (2, 'next', decode(repeat('22', 32), 'hex'))
ON CONFLICT (version) DO NOTHING;

INSERT INTO forge_plugin_migrations (plugin_id, version, name, checksum)
VALUES
  ('forge.plugin.system', 1, 'system_init', decode(repeat('33', 32), 'hex')),
  ('forge.plugin.orders', 100, 'orders_init', decode(repeat('44', 32), 'hex')),
  ('forge.plugin.crm', 100, 'crm_init', decode(repeat('55', 32), 'hex'))
ON CONFLICT (plugin_id, version) DO NOTHING;
