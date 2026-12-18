-- Durable ciphertext for platform secrets (AI credentials, integration keys).
-- Values are opaque sealed bytes: the host wraps this store in the AEAD
-- envelope, so rows never contain plaintext.
CREATE TABLE IF NOT EXISTS public.forge_platform_secrets (
    path text NOT NULL PRIMARY KEY,
    ciphertext bytea NOT NULL,
    version integer DEFAULT 1 NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL
);
