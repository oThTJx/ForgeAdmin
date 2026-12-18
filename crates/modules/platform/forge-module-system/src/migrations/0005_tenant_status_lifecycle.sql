-- W7-4b: tenant lifecycle statuses beyond active/disabled.
-- contract: widen the status check in place; existing rows stay valid, no data
-- is dropped, and the table plus dependents are untouched.
-- Applied databases keep their rows; only the allowed set widens.
ALTER TABLE forge_tenants DROP CONSTRAINT IF EXISTS forge_tenants_status_check;
ALTER TABLE forge_tenants
    ADD CONSTRAINT forge_tenants_status_check
    CHECK (status IN ('active', 'disabled', 'suspended', 'pending_deletion'));
