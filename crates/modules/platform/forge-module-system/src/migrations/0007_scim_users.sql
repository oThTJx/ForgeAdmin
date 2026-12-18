-- W7-5b: SCIM-provisioned tenant members.
-- One row per (tenant, external id); replaying a SCIM upsert updates in place.
CREATE TABLE IF NOT EXISTS forge_scim_users (
    tenant_id text NOT NULL,
    external_id text NOT NULL,
    user_id text NOT NULL,
    active boolean NOT NULL DEFAULT true,
    user_name text NOT NULL DEFAULT '',
    email text NOT NULL DEFAULT '',
    updated_at_unix bigint NOT NULL DEFAULT 0,
    PRIMARY KEY (tenant_id, external_id)
);
