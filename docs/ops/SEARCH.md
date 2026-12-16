---
audience: operator
status: active
title: Search grade strategy
---

# Search grade strategy

Pick a grade per surface. Do not invent a second search stack for Admin lists.

## Grades

| Grade | Use when | Implementation |
|-------|----------|----------------|
| **L0 Filter** | Admin resource lists | Query params → provider SQL (`_filter` / field filters). Default for CRUD. |
| **L1 PG FTS** | Docs / KB / long text | Postgres `tsvector` / `ts_rank` (see `forge-assistant` `docs.search`, audience + citations). |
| **L2 External** | Cross-service / fuzzy / vector | Out of tree. Host owns the client; Modules call via a Contribution or Capability — no mini ES inside Kernel. |

## Rules

1. AdminResource list search stays L0 unless the Module explicitly contributes an
   FTS column and documents it.
2. Assistant / agent retrieval that returns document bodies must keep **audience
   filtering + citations** (Plan 0.4). MemoryKb is tests-only.
3. Do not add embeddings or a product “search appliance” as a default Cargo
   feature; keep vector/hybrid behind an opt-in adapter if ever needed.
4. Cross-tenant search must inherit the same tenant / dept fail-closed filters as
   list APIs ([`MULTI-TENANCY.md`](MULTI-TENANCY.md)).

## Indexing

KB index helper: `scripts/kb/index-docs.mjs` (SQL + front-matter tags). Rebuild is
ops-owned; runtime only queries.
