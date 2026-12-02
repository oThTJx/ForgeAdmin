### Task 6: Document Storage Operations

**Files:**
- Modify: `README.md`
- Modify: `docs/UPGRADING.md`
- Modify: `docs/security/THREAT-MODEL.md`
- Modify: `CHANGELOG.md`

**Interfaces:**
- Produces operator guidance for upload intents, presigned URL TTL, object cleanup, and
  credentials.

- [ ] **Step 1: Add the checklist**

Document AWS credential-chain setup, S3 feature build, local fallback, URL expiry, private
downloads, bucket CORS requirements for browser PUT uploads, and the fact that upload
completion verifies size before hashing.

- [ ] **Step 2: Verify references**

Run: `rg -n "FORGE_STORAGE_DRIVER|upload-url|presign|credential chain" README.md docs/UPGRADING.md docs/security/THREAT-MODEL.md CHANGELOG.md`

Expected: all required operational concepts are present.

- [ ] **Step 3: Commit**

```bash
git add README.md docs/UPGRADING.md docs/security/THREAT-MODEL.md CHANGELOG.md
git commit -m "docs: publish object storage operations"
```
