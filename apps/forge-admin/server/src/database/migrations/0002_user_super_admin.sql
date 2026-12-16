-- contract: rename forge_users.is_platform_admin -> is_super_admin (pure column rename, no row rewrite; never edit 0001).
ALTER TABLE public.forge_users RENAME COLUMN is_platform_admin TO is_super_admin;
