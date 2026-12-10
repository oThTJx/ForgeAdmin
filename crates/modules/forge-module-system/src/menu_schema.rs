//! Additive menu presentation columns (migration 19 + ensure_schema).

/// FROZEN: host migration 19 embeds this text and checksum-mismatches on any
/// edit. New menu DDL belongs in [`MENU_BUTTONS_SQL`] + a fresh host migration
/// version. Applied after frozen `SCHEMA_SQL`. Guarded by `tests/migration_freeze.rs`.
pub const MENU_PRESENTATION_SQL: &str = r#"
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS icon TEXT;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS redirect TEXT;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS active_path TEXT;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS link_url TEXT;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS iframe BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS enabled BOOLEAN NOT NULL DEFAULT TRUE;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS keep_alive BOOLEAN NOT NULL DEFAULT TRUE;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS fixed_tab BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS hide_tab BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS always_show BOOLEAN NOT NULL DEFAULT TRUE;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS badge_dot BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS badge_text TEXT;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS query_params JSONB NOT NULL DEFAULT '{}'::jsonb;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS description TEXT;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS admin_edited BOOLEAN NOT NULL DEFAULT FALSE;

UPDATE forge_menus SET menu_type = 'menu'
 WHERE menu_type = 'button' AND path IS NOT NULL AND component_key IS NOT NULL;

WITH RECURSIVE doomed AS (
  SELECT id FROM forge_menus WHERE menu_type = 'button'
  UNION ALL
  SELECT m.id FROM forge_menus m JOIN doomed d ON m.parent_id = d.id
),
cleaned AS (
  SELECT r.id AS role_id,
         COALESCE(
           (SELECT jsonb_agg(to_jsonb(elem))
            FROM jsonb_array_elements_text(r.menu_ids) AS elem
            WHERE elem NOT IN (SELECT id FROM doomed)),
           '[]'::jsonb
         ) AS menu_ids
  FROM forge_roles r
)
UPDATE forge_roles r
SET menu_ids = c.menu_ids
FROM cleaned c
WHERE r.id = c.role_id;

WITH RECURSIVE doomed AS (
  SELECT id FROM forge_menus WHERE menu_type = 'button'
  UNION ALL
  SELECT m.id FROM forge_menus m JOIN doomed d ON m.parent_id = d.id
)
DELETE FROM forge_menus WHERE id IN (SELECT id FROM doomed);

UPDATE forge_menus
SET path = NULL,
    component_key = NULL,
    redirect = NULL,
    link_url = NULL,
    iframe = FALSE,
    active_path = NULL,
    query_params = '{}'::jsonb,
    fixed_tab = FALSE,
    hide_tab = FALSE
WHERE menu_type = 'dir';

DO $$
DECLARE
  conflict_path TEXT;
BEGIN
  SELECT path INTO conflict_path
  FROM forge_menus
  WHERE enabled AND path IS NOT NULL
  GROUP BY path
  HAVING COUNT(*) > 1
  LIMIT 1;
  IF conflict_path IS NOT NULL THEN
    RAISE EXCEPTION 'duplicate enabled menu path: %', conflict_path;
  END IF;
END $$;

DO $$
DECLARE
  bad_id TEXT;
BEGIN
  SELECT id INTO bad_id
  FROM forge_menus
  WHERE parent_id IS NOT NULL
    AND parent_id NOT IN (SELECT id FROM forge_menus)
  LIMIT 1;
  IF bad_id IS NOT NULL THEN
    RAISE EXCEPTION 'menu parent missing for: %', bad_id;
  END IF;

  SELECT c.id INTO bad_id
  FROM forge_menus c
  JOIN forge_menus p ON p.id = c.parent_id
  WHERE p.menu_type <> 'dir'
  LIMIT 1;
  IF bad_id IS NOT NULL THEN
    RAISE EXCEPTION 'menu parent is not dir for: %', bad_id;
  END IF;

  IF EXISTS (
    SELECT 1 FROM forge_menus WHERE menu_type NOT IN ('dir', 'menu', 'link')
  ) THEN
    RAISE EXCEPTION 'illegal menu_type remaining after button cleanup';
  END IF;

  WITH RECURSIVE walk AS (
    SELECT id, parent_id, ARRAY[id]::text[] AS path
    FROM forge_menus
    UNION ALL
    SELECT m.id, m.parent_id, w.path || m.id
    FROM forge_menus m
    JOIN walk w ON m.id = w.parent_id
    WHERE NOT (m.id = ANY(w.path))
  )
  SELECT id INTO bad_id
  FROM walk
  WHERE parent_id IS NOT NULL AND parent_id = ANY(path)
  LIMIT 1;
  IF bad_id IS NOT NULL THEN
    RAISE EXCEPTION 'menu parent cycle involving: %', bad_id;
  END IF;
END $$;

CREATE UNIQUE INDEX IF NOT EXISTS forge_menus_enabled_path_uidx
  ON forge_menus (path)
  WHERE enabled AND path IS NOT NULL;

DO $$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint WHERE conname = 'forge_menus_type_check'
  ) THEN
    ALTER TABLE forge_menus
      ADD CONSTRAINT forge_menus_type_check
      CHECK (menu_type IN ('dir', 'menu', 'link'));
  END IF;
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint WHERE conname = 'forge_menus_parent_not_self'
  ) THEN
    ALTER TABLE forge_menus
      ADD CONSTRAINT forge_menus_parent_not_self
      CHECK (parent_id IS NULL OR parent_id <> id);
  END IF;
END $$;
"#;

/// Buttons as first-class permission carriers (host migration 23 + `ensure_schema`).
///
/// Deliberately does **not** carry the frozen migration-19 cleanup: buttons are no
/// longer converted or deleted. Additive and idempotent; frozen once shipped.
pub const MENU_BUTTONS_SQL: &str = r#"
-- Buttons are pure permission carriers: no route/presentation surface.
UPDATE forge_menus
SET path = NULL,
    component_key = NULL,
    redirect = NULL,
    link_url = NULL,
    iframe = FALSE,
    active_path = NULL,
    query_params = '{}'::jsonb,
    visible = FALSE,
    keep_alive = FALSE,
    always_show = FALSE,
    fixed_tab = FALSE,
    hide_tab = FALSE,
    badge_dot = FALSE,
    badge_text = NULL
WHERE menu_type = 'button';

-- Dirs are structural only: they never derive permissions.
UPDATE forge_menus SET permission = NULL WHERE menu_type = 'dir';

DO $$
DECLARE
  bad_id TEXT;
BEGIN
  SELECT c.id INTO bad_id
  FROM forge_menus c
  JOIN forge_menus p ON p.id = c.parent_id
  WHERE (c.menu_type = 'button' AND p.menu_type NOT IN ('dir', 'menu'))
     OR (c.menu_type <> 'button' AND p.menu_type <> 'dir')
  LIMIT 1;
  IF bad_id IS NOT NULL THEN
    RAISE EXCEPTION 'menu parent type invalid for: %', bad_id;
  END IF;

  WITH RECURSIVE walk AS (
    SELECT id, parent_id, ARRAY[id]::text[] AS path
    FROM forge_menus
    UNION ALL
    SELECT m.id, m.parent_id, w.path || m.id
    FROM forge_menus m
    JOIN walk w ON m.id = w.parent_id
    WHERE NOT (m.id = ANY(w.path))
  )
  SELECT id INTO bad_id
  FROM walk
  WHERE parent_id IS NOT NULL AND parent_id = ANY(path)
  LIMIT 1;
  IF bad_id IS NOT NULL THEN
    RAISE EXCEPTION 'menu parent cycle involving: %', bad_id;
  END IF;
END $$;

DO $$
BEGIN
  ALTER TABLE forge_menus DROP CONSTRAINT IF EXISTS forge_menus_type_check;
  ALTER TABLE forge_menus
    ADD CONSTRAINT forge_menus_type_check
    CHECK (menu_type IN ('dir', 'menu', 'button', 'link'));
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint WHERE conname = 'forge_menus_parent_not_self'
  ) THEN
    ALTER TABLE forge_menus
      ADD CONSTRAINT forge_menus_parent_not_self
      CHECK (parent_id IS NULL OR parent_id <> id);
  END IF;
END $$;
"#;

#[cfg(test)]
mod tests {
    use super::{MENU_BUTTONS_SQL, MENU_PRESENTATION_SQL};

    #[test]
    fn presentation_sql_fail_closes_on_parent_cycles() {
        assert!(
            MENU_PRESENTATION_SQL.contains("menu parent cycle involving"),
            "migration 19 must detect parent cycles before indexes"
        );
        assert!(MENU_PRESENTATION_SQL.contains("WITH RECURSIVE walk AS"));
        assert!(MENU_PRESENTATION_SQL.contains("parent_id = ANY(path)"));
    }

    #[test]
    fn frozen_presentation_sql_keeps_its_published_shape() {
        assert!(
            MENU_PRESENTATION_SQL.contains("CHECK (menu_type IN ('dir', 'menu', 'link'))"),
            "migration 19 bytes are frozen; the widened type check lives in MENU_BUTTONS_SQL"
        );
        assert!(MENU_PRESENTATION_SQL.contains("illegal menu_type remaining after button cleanup"));
    }

    #[test]
    fn buttons_sql_keeps_buttons_and_widens_type_check() {
        assert!(
            !MENU_BUTTONS_SQL.contains("DELETE FROM forge_menus"),
            "buttons are first-class rows now, not deleted during ensure_schema"
        );
        assert!(
            MENU_BUTTONS_SQL.contains("menu_type IN ('dir', 'menu', 'button', 'link')"),
            "type check must accept buttons"
        );
        assert!(
            MENU_BUTTONS_SQL.contains("DROP CONSTRAINT IF EXISTS forge_menus_type_check"),
            "constraint must be re-added so existing databases widen the allowed set"
        );
        assert!(
            MENU_BUTTONS_SQL
                .contains("WHERE (c.menu_type = 'button' AND p.menu_type NOT IN ('dir', 'menu'))"),
            "buttons may hang off dir or menu parents"
        );
        assert!(
            MENU_BUTTONS_SQL.contains("menu parent cycle involving"),
            "parent cycle detection must survive in the append-only migration"
        );
        assert!(MENU_BUTTONS_SQL.contains("SET permission = NULL WHERE menu_type = 'dir'"));
    }
}
