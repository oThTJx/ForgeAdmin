# Storage: OpenDAL Local And S3 Design

**Status:** Approved direction; pending written-spec review  
**Date:** 2026-12-09  
**Scope:** File storage configuration, object-byte adapters, direct upload, and file
routes.

## Goal

Make local filesystem storage the default, first-class file backend while using a
mature storage engine for both local and S3-compatible object storage.

The implementation must remove the current split between an environment-only
local driver and an Admin-configurable S3 driver. It must also remove the old
Base64 upload path, the fake live-S3 backend, and runtime compatibility switches
that exist only to support superseded development behavior.

## Constraints

- The repository MSRV is Rust 1.88.
- Use OpenDAL 0.57 with only the FS, memory, S3, retry, timeout, and Tokio
  executor features required by the product.
- Do not hand-write SigV4 or storage-provider cryptography.
- Local storage is the bootstrap and default backend.
- S3-compatible storage remains selectable at runtime without a Cargo rebuild.
- Object keys remain server-generated and cannot be selected by uploaders.
- PostgreSQL remains the authority for file metadata and upload intents.
- No compatibility layer is required for the old storage environment variables,
  old upload route, old provider metadata, or old fake S3 backend.
- Existing user-owned worktree changes must not be modified or reverted.

## Architecture

```text
Storage module / run artifacts
            |
      forge-contracts::storage
            |
       OpenDAL-backed adapters
       +---------+----------+
       |                    |
  Local filesystem    S3 / OSS-compatible
```

### Contract and shared runtime

`forge-contracts::storage` owns the storage port and DTOs. It must not depend on
OpenDAL, Axum, PostgreSQL, or a product Module.

`forge-storage` owns:

- Upload policy and filename/extension validation.
- HMAC upload tokens for the local upload proxy.
- In-memory test storage.
- Shared OpenDAL error mapping and request/response metadata mapping.
- An object stream type that hides OpenDAL from contract consumers.

`forge-storage-s3` owns the OpenDAL S3 backend:

- Endpoint, region, bucket, root prefix, addressing style, TLS policy, retry, and
  timeout configuration.
- Ambient, static, and assume-role credential modes.
- Presigned upload requests.
- S3 error classification.

The fake S3 backend and the `live` Cargo feature are removed. S3 support is
compiled into the product host, and selection happens only through persisted
storage-provider configuration.

### Module ownership

`forge.module.storage` owns:

- File metadata and upload-intent HTTP behavior.
- Local signed-upload proxy serving.
- Streaming download and streamed SHA-256 verification.
- Object cleanup associated with expired upload intents.
- File-library and provider capabilities exposed to the frontend.

`forge.module.integrations` owns persisted infrastructure-provider
configuration and secret storage. Its storage provider catalog contains:

1. `local` — built-in local filesystem provider.
2. `s3` — generic S3/OSS-compatible provider.

Only one storage provider is active for new uploads. Saved inactive provider
configuration and secrets remain available for files previously associated with
that provider.

## Object Store Port

The port is rewritten for streaming and typed failures. The exact Rust names may
be adjusted during implementation, but the semantics are fixed:

```text
put(bytes::Bytes, content_type) -> ObjectMetadata
write(AsyncRead, content_type, max_bytes) -> ObjectMetadata
open(key, optional range) -> ObjectRead { metadata, AsyncRead }
head(key) -> ObjectMetadata
delete(key) -> ()
sign_upload(request) -> SignedUpload
```

Requirements:

- `put` uses `bytes::Bytes` and managed writes/multipart upload where the
  OpenDAL backend supports them.
- `write` accepts a bounded stream and is used by the local upload proxy, so the
  proxy never buffers a complete uploaded object.
- `open` returns a stream and is used by downloads and upload-completion hash
  verification.
- `get_bytes` is at most a convenience helper with an explicit size bound; no
  production route may use it to buffer an unbounded object.
- `ObjectStoreError` distinguishes:
  - `NotFound`
  - `Forbidden`
  - `RateLimited`
  - `Unavailable`
  - `Invalid`
  - `Conflict`
  - `Backend`
- OpenDAL `ErrorKind` values map to those variants. In particular,
  `PermissionDenied` must never be reported as `NotFound`.
- Backend error text exposed over HTTP is sanitized; detailed errors are logged.

The previous signed-download method is removed. Product downloads are
authorized and streamed through `GET /admin/files/{id}/download`; there is no
parallel signed-download issuance path.

## Local Backend

The local backend uses an OpenDAL FS operator rooted at the deployment-owned
directory.

Environment configuration:

| Variable | Default | Purpose |
|---|---|---|
| `FORGE_STORAGE_LOCAL_ROOT` | `./data/files` | Canonical local object root |
| `FORGE_STORAGE_UPLOAD_SIGNING_KEY` | loopback-only development fallback | HMAC key for local upload URLs |
| `FORGE_MAX_UPLOAD_BYTES` | `10485760` | Maximum object size |
| `FORGE_UPLOAD_EXTS` | existing built-in list | Extensions allowed |
| `FORGE_UPLOAD_INTENT_TTL_SECS` | `900` | Signed upload and intent lifetime |
| `FORGE_STORAGE_QUOTA_BYTES` | `0` | Per-owner quota; zero means unlimited |

Rules:

- The local root is not editable from Admin. Deployment configuration owns the
  filesystem boundary.
- The root is canonicalized when the operator is built.
- Local reads and writes use OpenDAL's asynchronous FS operations.
- A non-loopback deployment must provide a sufficiently strong upload signing
  key. A loopback development fallback logs a warning.
- The local provider exposes a read/write probe and participates in readiness.

### Local direct upload

Local storage supports the same browser direct-upload flow as S3:

1. Admin creates an upload intent and a signed same-origin upload URL.
2. The browser sends `PUT` with the required signed headers.
3. The upload endpoint verifies the token, intent ownership state, expiry,
   content type, and maximum size while streaming the request into the local
   store.
4. The browser calls the completion endpoint.

The upload token includes the intent ID, object key, content type, maximum size,
and expiry. The public upload route accepts no raw object key from the caller.

The upload target returned to the browser distinguishes:

- `direct`: an absolute third-party S3-compatible URL.
- `api_proxy`: an API-relative path such as `/files/upload?token=...`.

The frontend resolves `api_proxy` against its configured Admin API base URL.
This supports both the normal `/api` reverse proxy and an absolute
`VITE_API_URL` without making the backend hard-code a frontend deployment
prefix.

The Base64 route `POST /admin/files` is removed. The frontend no longer contains
a Base64 fallback.

## S3-Compatible Backend

The provider configuration contains:

| Field | Required | Notes |
|---|---|---|
| `bucket` | yes | Bucket/container |
| `region` | yes | Defaults to `us-east-1`; use `auto` where the provider ignores it |
| `endpoint` | no | Required for most compatible providers |
| `prefix` | no | Defaults to `objects` |
| `addressing_style` | yes | `path` or `virtual_host` |
| `allow_http` | no | Explicit opt-in; rejected unless endpoint is HTTP |
| `credential_mode` | yes | `ambient`, `static`, or `assume_role` |
| `access_key_id` | mode-dependent | Static/assume-role source credential |
| `secret_access_key` | mode-dependent | Write-only secret |
| `session_token` | no | Write-only secret |
| `role_arn` | mode-dependent | Assume-role target |
| `external_id` | no | Write-only secret when used |

Rules:

- `ambient` uses environment variables, AWS profile, IAM role, ECS, or EKS
  credentials through OpenDAL.
- `static` requires both access key and secret key and rejects partial input.
- `assume_role` requires a role ARN and a working source-credential chain.
- `virtual_host` is required by providers such as Alibaba OSS where path-style
  requests are rejected.
- `path` is the default for MinIO-style endpoints.
- HTTP endpoints require `allow_http=true`; UI and API validation fail closed
  when a plaintext endpoint is not explicitly accepted.
- Presigned uploads bind `Content-Type` and return all headers that the browser
  must send unchanged.
- Presigned URLs must expose the backend's actual scheme, host, port, bucket,
  addressing style, and signed query parameters.
- The old `public_base_url`, raw S3 signing key, and unsigned fake URLs are
  removed.

The completion route checks exact expected size and computes SHA-256 while
streaming the object. Oversized or mismatched objects are deleted best-effort.

## Provider Selection And Data Identity

The active storage provider is persisted in the integrations vault. If no
storage provider exists after migrations, startup creates and applies `local`.

For correctness across provider changes:

- `forge_files` records the provider key and a non-secret backend fingerprint.
- `forge_file_upload_intents` records the same provider identity.
- New uploads use the active provider.
- Download, delete, completion, and reaper operations resolve the provider
  recorded on the file/intent instead of silently using the current default.
- A backend fingerprint covers the non-secret identity fields: backend kind,
  endpoint, bucket, prefix, addressing style, or local root.
- If the saved provider configuration no longer matches a file's fingerprint,
  access fails closed with an explicit backend-identity error. The system must
  never read a same-named key from a different bucket or local root.
- Switching provider or changing identity fields requires an explicit
  frontend warning. A future migration tool may move historical files; this
  design does not claim online data migration.

Inactive provider rows are not deleted when another storage provider becomes
active. Their configuration and secrets remain available so previously
associated files can still resolve their backend.

## Startup Order

The storage bootstrap and integrations apply order is:

1. Build the local bootstrap OpenDAL operator.
2. Assemble Modules and validate Contributions.
3. Run migrations.
4. Ensure the storage provider table exists and seed `local` only when no
   storage provider has ever been saved.
5. Apply the active storage provider and probe it.
6. Build storage HTTP state.
7. Mount routes and begin serving.

Provider application must move after migrations. The previous pre-migration
HotSwap attempt is removed.

If the active provider fails to build or probe:

- Startup fails closed when it was explicitly selected as active.
- No request is served against an implicitly different backend.
- The apply result is recorded without exposing secrets.

## HTTP Surface

The file module exposes:

- `GET /admin/files`
- `GET /admin/files/capabilities`
- `POST /admin/files/upload-url`
- `PUT /files/upload?token=...` as a public, token-authorized local upload
  endpoint
- `POST /admin/files/{intent_id}/complete`
- `GET /admin/files/{id}/download`
- `DELETE /admin/files/{id}`
- `POST /admin/files/reaper`

`GET /admin/files/capabilities` returns the active provider, backend kind,
direct-upload support, limits, and allowed extensions. It does not reveal
credentials or secret endpoint components.

Downloads stream from the resolved backend. The response still applies the
file owner/scope check before opening the object.

Upload completion returns the durable file record. Clients obtain bytes through
the authorized download route; completion does not mint a second signed
download URL.

The reaper removes expired incomplete intents and attempts to delete their
orphaned objects. It reports both metadata and object cleanup counts.

## Configuration UI

The existing file configuration page becomes a two-provider console:

- Local filesystem card, listed first and selected by default.
- S3-compatible card.

The local card explains that the root is deployment-owned and shows its
configured status without offering an arbitrary path editor.

The S3 card uses typed controls:

- addressing-style select
- credential-mode select
- conditional required fields
- write-only secret handling
- explicit HTTP warning
- save/test and activate behavior

The file library has one upload path. It always requests an upload intent and
then resolves the returned `direct` or `api_proxy` target. Both target kinds use
the same upload-intent completion endpoint.

## Security

- Raw user filenames never become object keys.
- Local upload tokens are scoped to one intent and expire.
- Content type and maximum size are validated before metadata becomes visible.
- Download authorization occurs before any backend read or signed URL issuance.
- Secret values never enter audit records, logs, capabilities responses, or
  frontend state after save.
- HTTP object endpoints are rejected unless explicitly allowed.
- Backend and provider errors are sanitized before reaching clients.

## Testing

Contract tests run the same suite against memory, temporary local files, and a
deterministic mocked S3/OpenDAL boundary.

Required cases:

- Memory/local/S3 adapters produce equivalent metadata and stream semantics.
- Local writes and reads do not use blocking filesystem calls in async request
  paths.
- Local direct upload enforces token expiry, intent state, content type, and
  maximum size.
- Upload completion hashes through the stream and does not buffer the whole
  object.
- Download streams through the response.
- Expired intents remove their objects.
- A failed provider apply leaves the previous active provider intact and
  records `apply_error`.
- A file associated with provider A never falls back to provider B.
- Backend fingerprint mismatch fails closed.
- S3 presigning signs content type and emits the matching client headers.
- S3 path-style and virtual-host-style URLs are generated correctly.
- HTTP endpoint validation fails without explicit `allow_http`.
- Ambient/static/assume-role credential modes reject incomplete configuration.
- OpenDAL `PermissionDenied`, `RateLimited`, `Unavailable`, and `NotFound`
  errors map to distinct contract errors.
- The old Base64 upload route returns no successful upload behavior because it
  is removed from the route tree.

Frontend verification:

- Local is visible, default, and activatable.
- S3 credential-mode fields switch required state correctly.
- Saving local or S3 uses the same file-library upload flow.
- No frontend path references `direct_upload=false` fallback behavior.

Repository verification:

```powershell
cargo test -p forge-storage
cargo test -p forge-storage-s3
cargo test -p forge-module-storage
cargo test -p forge-module-integrations
cargo test -p forge-admin-server
cargo check -p forge-admin-server
pnpm --dir apps/forge-admin/web lint
pnpm --dir apps/forge-admin/web typecheck
pnpm --dir apps/forge-admin/web test
pnpm --dir apps/forge-admin/web build
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
```

A live MinIO/OSS-compatible probe remains opt-in because it requires external
credentials. Its absence must not be represented as a passed integration test.

## Documentation Impact

Update:

- `.env.example`
- `docs/CONFIGURATION.md`
- `docs/GETTING-STARTED.md` where storage setup is discussed
- `docs/STABILITY.md`
- `docs/UPGRADING.md`
- `docs/TROUBLESHOOTING.md`
- `docs/ops/BACKUP.md`
- `docs/ops/RUNBOOKS.md`
- `README.md` and `apps/forge-admin/README.md` where storage behavior is stated
- `CHANGELOG.md`

Documentation must remove:

- `FORGE_STORAGE_DRIVER`
- `FORGE_STORAGE_DIR`
- `FORGE_S3_*`
- the `storage-s3` Cargo feature
- Base64 upload fallback
- fake S3/local signed-URL claims

## Out Of Scope

- Native Aliyun OSS, Tencent COS, or Cloudflare R2 provider-specific presets.
- Online migration of historical objects when a provider identity changes.
- Compatibility aliases for removed environment variables, routes, APIs, or
  frontend behavior.
- A second frontend upload implementation.

## Acceptance Criteria

- Local appears in file configuration, is the first-boot default, and can upload,
  download, delete, probe, and be re-selected.
- S3/OSS-compatible storage can be configured without a rebuild and handles
  path-style and virtual-host-style endpoints.
- Local and S3 use one upload-intent contract and no Base64 fallback.
- Downloads and upload completion stream object bytes.
- Provider/backend identity is recorded and checked for every stored file.
- Applying a broken provider never redirects requests to a different backend.
- Backend errors are classified without masking authorization or availability
  failures as NotFound.
- All listed focused tests and structural gates pass, or unavailable external
  probes are reported as unverified.
