### Task 4: Add Direct Upload Intent Routes

**Files:**
- Modify: `crates/capabilities/forge-module-storage/src/routes.rs`
- Modify: `crates/capabilities/forge-module-storage/src/lib.rs`
- Test: `crates/capabilities/forge-module-storage/tests/upload_intents.rs`

**Interfaces:**
- Produces `POST /admin/files/upload-url`, returning
  `{intent_id,url,key,expires_at,headers}`.
- Produces `POST /admin/files/{intent_id}/complete`, returning a `FileRecord`.
- Produces `GET /admin/files/{id}/download`.

- [ ] **Step 1: Write failing HTTP tests**

Cover valid intent, foreign owner, expired intent, missing object, wrong size/content type,
already-completed intent, local-driver unsupported behavior, and successful completion. Assert
an oversized `head` result is rejected and deleted without calling `get_bytes`, and assert
other invalid objects are deleted best-effort.

- [ ] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-module-storage --test upload_intents`

Expected: FAIL because the routes do not exist.

- [ ] **Step 3: Implement intent routes**

Generate the key server-side and store the intent before signing. On completion call `head`,
reject oversized objects before downloading, verify content type, read the bounded object,
compute SHA-256, call `complete_upload_intent`, and return a signed download descriptor only
after metadata exists.

- [ ] **Step 4: Run test to verify pass**

Run: `cargo test -p forge-module-storage --test upload_intents`

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/capabilities/forge-module-storage/src/routes.rs crates/capabilities/forge-module-storage/src/lib.rs crates/capabilities/forge-module-storage/tests/upload_intents.rs
git commit -m "feat: add direct file upload intents"
```

