### Task 5: Wire Local And S3 Drivers Into The Host

**Files:**
- Modify: `apps/forge-admin/server/Cargo.toml`
- Modify: `apps/forge-admin/server/src/config.rs`
- Modify: `apps/forge-admin/server/src/app.rs`
- Modify: `apps/forge-admin/server/src/migrations.rs`
- Modify: `.env.example`
- Modify: `docs/STABILITY.md`
- Test: `apps/forge-admin/server/src/config.rs`

**Interfaces:**
- Adds host migration `14-file-upload-intents`.
- `FORGE_STORAGE_DRIVER=local|s3`.
- `FORGE_UPLOAD_INTENT_TTL_SECS=900`.
- `storage-s3` Cargo feature enables `forge-storage-s3/live`.
- Binds one `Arc<dyn ObjectStore>` selected by config.

- [ ] **Step 1: Write failing config/wiring tests**

Assert local builds a `LocalObjectStore`, s3 without bucket fails, invalid driver fails, and
`GET /admin/files` still works with both fake/native stores.

- [ ] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-admin-server --bin forge-admin`

Expected: FAIL because the driver selection is absent.

- [ ] **Step 3: Implement host storage selection**

Keep local file bytes under `FORGE_STORAGE_DIR` using `LocalObjectStore`. Construct
`S3ObjectStore::connect_live(S3Config::from_env()?)` only with `storage-s3`. Add migration 14
and pass both stores into `StorageState`.

- [ ] **Step 4: Run tests to verify pass**

Run:

```powershell
cargo test -p forge-admin-server --bin forge-admin
cargo check -p forge-admin-server --features storage-s3
```

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/server/Cargo.toml apps/forge-admin/server/src/config.rs apps/forge-admin/server/src/app.rs apps/forge-admin/server/src/migrations.rs .env.example docs/STABILITY.md Cargo.lock
git commit -m "feat: support local and s3 admin storage"
```

