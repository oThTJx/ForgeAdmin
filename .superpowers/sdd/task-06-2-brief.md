### Task 2: Add Upload Intent Metadata Contracts

**Files:**
- Modify: `crates/capabilities/forge-module-storage/src/store.rs`
- Modify: `crates/capabilities/forge-module-storage/src/pg_store.rs`
- Modify: `crates/capabilities/forge-module-storage/src/lib.rs`
- Test: `crates/capabilities/forge-module-storage/tests/upload_intents.rs`

**Interfaces:**

```rust
pub struct FileUploadIntent {
    pub id: String,
    pub object_key: String,
    pub filename: String,
    pub content_type: String,
    pub expected_size: u64,
    pub uploaded_by: String,
    pub expires_at_unix: u64,
    pub completed_at_unix: Option<u64>,
}

pub trait FileStore: Send + Sync {
    // existing methods
    fn create_upload_intent(&self, intent: FileUploadIntent) -> FileFuture<'_, ()>;
    fn get_upload_intent(&self, id: String) -> FileFuture<'_, Option<FileUploadIntent>>;
    fn complete_upload_intent(
        &self,
        id: String,
        record: FileRecord,
    ) -> FileFuture<'_, ()>;
}
```

- [ ] **Step 1: Write failing intent-store tests**

Test create/get, one-time completion, missing intent, already-completed intent, and ownership
fields. For Postgres, force an insert conflict and assert no `forge_files` row commits.

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test -p forge-module-storage --test upload_intents`

Expected: FAIL because intent methods/types do not exist.

- [ ] **Step 3: Implement memory and Postgres stores**

Add `forge_file_upload_intents`; make `complete_upload_intent` insert metadata and update the
intent in one SQL transaction with `WHERE completed_at_unix IS NULL`.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p forge-module-storage --test upload_intents`

Expected: PASS; Postgres cases skip when unconfigured.

- [ ] **Step 5: Commit**

```bash
git add crates/capabilities/forge-module-storage/src/store.rs crates/capabilities/forge-module-storage/src/pg_store.rs crates/capabilities/forge-module-storage/src/lib.rs crates/capabilities/forge-module-storage/tests/upload_intents.rs
git commit -m "feat: add file upload intents"
```

