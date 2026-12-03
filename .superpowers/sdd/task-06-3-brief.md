### Task 3: Route Bytes Through ObjectStore

**Files:**
- Modify: `crates/capabilities/forge-module-storage/src/routes.rs`
- Modify: `crates/capabilities/forge-module-storage/src/lib.rs`
- Modify: `crates/capabilities/forge-module-storage/Cargo.toml`
- Test: `crates/capabilities/forge-module-storage/tests/object_routes.rs`

**Interfaces:**

```rust
pub struct StorageState {
    /* config + metadata store + Arc<dyn ObjectStore> */
}

impl StorageState {
    pub fn new(
        config: StorageConfig,
        metadata: Arc<dyn FileStore>,
        objects: Arc<dyn ObjectStore>,
    ) -> Self;
    pub fn object_store(&self) -> &Arc<dyn ObjectStore>;
}
```

- [ ] **Step 1: Write failing route tests**

Use a fake `ObjectStore` to assert base64 upload calls `put`, download succeeds through the fake,
delete calls `delete`, authorization happens before both, and backend inconsistency returns
500 without metadata leakage.

- [ ] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-module-storage --test object_routes`

Expected: FAIL because routes access local paths directly.

- [ ] **Step 3: Implement object-backed routes**

Keep `POST /admin/files` compatibility. Read via `get_bytes`; delete bytes and metadata with
explicit error handling. For sensitive objects require proxy bytes; otherwise permit a
redirect only when the route explicitly issues a signed URL.

- [ ] **Step 4: Run test to verify pass**

Run: `cargo test -p forge-module-storage --test object_routes`

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/capabilities/forge-module-storage/src/routes.rs crates/capabilities/forge-module-storage/src/lib.rs crates/capabilities/forge-module-storage/Cargo.toml crates/capabilities/forge-module-storage/tests/object_routes.rs Cargo.lock
git commit -m "feat: route admin files through object storage"
```

