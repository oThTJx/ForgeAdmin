/**
 * Shared Admin provider conformance cases.
 * Adapters supply a harness factory; the suite drives a mock HTTP backend.
 */

export type ConformanceListOpts = {
  page?: number;
  pageSize?: number;
  start?: number;
  limit?: number;
  filters?: Array<{ field: string; operator: string; value?: unknown }>;
  sorters?: Array<{ field: string; order: "asc" | "desc" }>;
  expand?: string[];
};

export type ConformanceHarness = {
  list(
    resource: string,
    opts?: ConformanceListOpts,
  ): Promise<{ data: unknown[]; total: number }>;
  getOne(resource: string, id: string): Promise<unknown>;
  create(resource: string, variables: Record<string, unknown>): Promise<unknown>;
  update(
    resource: string,
    id: string,
    variables: Record<string, unknown>,
    meta?: { idempotencyKey?: string; ifMatch?: string },
  ): Promise<unknown>;
  deleteOne(resource: string, id: string): Promise<unknown>;
  deleteMany(resource: string, ids: string[]): Promise<unknown>;
  customAction(
    resource: string,
    action: string,
    opts?: {
      recordId?: string;
      ids?: string[];
      input?: unknown;
      idempotencyKey?: string;
    },
  ): Promise<unknown>;
  can(resource: string, action: string): Promise<boolean>;
  getMeta(): Promise<{
    schema_version: number;
    checksum: string;
    resources: Array<{
      id: string;
      relations: Array<{ target_resource: string }>;
      actions: Array<{ name: string; accessible: boolean }>;
      views: { list: string[] };
    }>;
  }>;
  createSavedView(body: {
    resource_id: string;
    name: string;
    columns: string[];
    shared?: boolean;
  }): Promise<{ id: string }>;
  updateSavedView(
    id: string,
    body: { name?: string; columns?: string[] },
  ): Promise<{ id: string }>;
  deleteSavedView(id: string): Promise<void>;
};

export type ConformanceFactory = (ctx: {
  fetchImpl: typeof fetch;
  baseUrl: string;
  onUnauthorized: () => void;
}) => ConformanceHarness | Promise<ConformanceHarness>;

export type ConformanceAssert = {
  equal: (actual: unknown, expected: unknown, message?: string) => void;
  deepEqual: (actual: unknown, expected: unknown, message?: string) => void;
  ok: (value: unknown, message?: string) => void;
  rejects: (promise: Promise<unknown>, status?: number) => Promise<void>;
};

type MockRecord = {
  id: string;
  data: Record<string, unknown>;
  version: number;
};

function json(body: unknown, status = 200, headers: Record<string, string> = {}) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json", ...headers },
  });
}

/** Deterministic in-memory Admin HTTP backend for conformance. */
export function createConformanceBackend() {
  const store = new Map<string, MockRecord>([
    ["o1", { id: "o1", data: { id: "o1", title: "alpha", customer_id: "c1" }, version: 1 }],
    ["o2", { id: "o2", data: { id: "o2", title: "beta", customer_id: "c2" }, version: 3 }],
  ]);
  const customers = new Map<string, MockRecord>([
    ["c1", { id: "c1", data: { id: "c1", name: "Acme" }, version: 1 }],
  ]);
  const savedViews = new Map<
    string,
    { id: string; resource_id: string; name: string; columns: string[]; shared: boolean }
  >();
  const idempotency = new Map<string, Response>();
  let denyUpdate = false;
  let force401 = false;

  function parseUrl(input: RequestInfo | URL): URL {
    const raw = String(input);
    return new URL(raw, "http://conformance.local");
  }

  const fetchImpl: typeof fetch = async (input, init) => {
    const url = parseUrl(input);
    const method = (init?.method ?? "GET").toUpperCase();
    const headers = new Headers(init?.headers);
    const path = url.pathname.replace(/^\/api/, "");

    if (force401) {
      return json({ code: "unauthorized", error: "expired" }, 401);
    }

    if (path === "/admin/access" && method === "GET") {
      const resource = url.searchParams.get("resource") ?? "";
      const action = url.searchParams.get("action") ?? "";
      if (denyUpdate && resource === "orders" && action === "update") {
        return json({ can: false });
      }
      return json({ can: true });
    }

    if (path === "/admin/meta" && method === "GET") {
      return json({
        schema_version: 1,
        checksum: "conformance-checksum",
        resources: [
          {
            id: "orders",
            owner_id: "forge.extension.orders",
            access_permission: "orders.access",
            fields: [
              {
                key: "title",
                kind: "text",
                list: "read_write",
                form: "read_write",
                detail: "read_write",
                filterable: true,
                sortable: true,
                searchable: true,
                exportable: true,
                importable: true,
              },
            ],
            views: {
              list: ["title", "customer_id"],
              create: ["title"],
              edit: ["title"],
              detail: ["title"],
            },
            filters: [{ key: "by_title", field: "title" }],
            relations: denyUpdate
              ? []
              : [
                  {
                    name: "customer_id",
                    kind: "belongs_to",
                    target_resource: "customers",
                    readable: true,
                    writable: false,
                  },
                ],
            actions: [
              {
                name: "publish",
                kind: "record",
                visible: true,
                accessible: true,
                require_idempotency: true,
              },
            ],
            import_fields: ["title"],
            export_fields: ["title"],
          },
        ],
      });
    }

    if (path === "/admin/saved-views" && method === "GET") {
      const resource = url.searchParams.get("resource") ?? "";
      const data = [...savedViews.values()].filter((v) => v.resource_id === resource);
      return json({ data });
    }

    if (path === "/admin/saved-views" && method === "POST") {
      const body = JSON.parse(String(init?.body ?? "{}")) as {
        resource_id: string;
        name: string;
        columns: string[];
        shared?: boolean;
      };
      // Revalidate against current access: only list fields allowed.
      const allowed = new Set(["title", "customer_id"]);
      for (const col of body.columns ?? []) {
        if (!allowed.has(col)) {
          return json({ code: "forbidden", error: `column not allowed: ${col}` }, 403);
        }
      }
      const id = `sv-${savedViews.size + 1}`;
      const row = {
        id,
        resource_id: body.resource_id,
        name: body.name,
        columns: body.columns,
        shared: Boolean(body.shared),
      };
      savedViews.set(id, row);
      return json({ data: row });
    }

    const savedMatch = path.match(/^\/admin\/saved-views\/([^/]+)$/);
    if (savedMatch) {
      const id = decodeURIComponent(savedMatch[1]!);
      if (method === "PATCH") {
        const body = JSON.parse(String(init?.body ?? "{}")) as {
          name?: string;
          columns?: string[];
        };
        const row = savedViews.get(id);
        if (!row) return json({ code: "not_found", error: "missing" }, 404);
        if (body.name) row.name = body.name;
        if (body.columns) row.columns = body.columns;
        return json({ data: row });
      }
      if (method === "DELETE") {
        savedViews.delete(id);
        return json({ ok: true });
      }
    }

    if (path === "/admin/orders/batch-delete" && method === "POST") {
      const body = JSON.parse(String(init?.body ?? "{}")) as { ids?: string[] };
      for (const id of body.ids ?? []) store.delete(id);
      return json({ data: { deleted: body.ids ?? [] } });
    }

    const actionMatch = path.match(
      /^\/admin\/orders(?:\/([^/]+))?\/actions\/([^/]+)$/,
    );
    if (actionMatch && method === "POST") {
      const recordId = actionMatch[1];
      const action = actionMatch[2]!;
      const key = headers.get("Idempotency-Key");
      if (key && idempotency.has(key)) {
        return idempotency.get(key)!.clone();
      }
      const result = json({
        data: {
          action,
          recordId: recordId ?? null,
          replay: false,
        },
      });
      if (key) idempotency.set(key, result.clone());
      return result;
    }

    if (path === "/admin/orders" && method === "GET") {
      let rows = [...store.values()];
      // Nested Refine filters.
      let index = 0;
      while (url.searchParams.has(`filters[${index}][field]`)) {
        const field = url.searchParams.get(`filters[${index}][field]`)!;
        const operator = url.searchParams.get(`filters[${index}][operator]`)!;
        const value = url.searchParams.get(`filters[${index}][value]`) ?? "";
        rows = rows.filter((row) => {
          const raw = String(row.data[field] ?? "");
          if (operator === "eq") return raw === value;
          if (operator === "contains") return raw.includes(value);
          return true;
        });
        index += 1;
      }
      const sortField = url.searchParams.get("sorters[0][field]")
        ?? url.searchParams.get("_sort");
      const sortOrder = url.searchParams.get("sorters[0][order]")
        ?? url.searchParams.get("_order")
        ?? "asc";
      if (sortField) {
        rows.sort((a, b) => {
          const av = String(a.data[sortField] ?? "");
          const bv = String(b.data[sortField] ?? "");
          return sortOrder === "desc" ? bv.localeCompare(av) : av.localeCompare(bv);
        });
      }
      const start = Number(url.searchParams.get("_start") ?? "0");
      const end = Number(
        url.searchParams.get("_end") ?? String(start + rows.length),
      );
      const page = rows.slice(start, end).map((row) => {
        const data = { ...row.data };
        if (url.searchParams.getAll("expand").includes("customer")) {
          const customer = customers.get(String(row.data.customer_id ?? ""));
          (data as Record<string, unknown>).customer = customer?.data ?? null;
        }
        return data;
      });
      return json({ data: page, total: rows.length });
    }

    if (path === "/admin/orders" && method === "POST") {
      const body = JSON.parse(String(init?.body ?? "{}")) as {
        data?: Record<string, unknown>;
      };
      const id = `o${store.size + 1}`;
      const data = { id, ...(body.data ?? {}) };
      store.set(id, { id, data, version: 1 });
      return json({ data });
    }

    const one = path.match(/^\/admin\/orders\/([^/]+)$/);
    if (one) {
      const id = decodeURIComponent(one[1]!);
      const row = store.get(id);
      if (method === "GET") {
        if (!row) return json({ code: "not_found", error: "missing" }, 404);
        return json({ data: row.data });
      }
      if (method === "PATCH" || method === "PUT") {
        if (!row) return json({ code: "not_found", error: "missing" }, 404);
        if (denyUpdate) {
          return json({ code: "forbidden", error: "denied" }, 403);
        }
        const ifMatch = headers.get("If-Match");
        if (ifMatch) {
          const expected = Number(ifMatch.replace(/W\//, "").replace(/"/g, ""));
          if (expected !== row.version) {
            return json(
              { code: "conflict", error: "version mismatch" },
              409,
            );
          }
        }
        const key = headers.get("Idempotency-Key");
        if (key && idempotency.has(key)) {
          return idempotency.get(key)!.clone();
        }
        const body = JSON.parse(String(init?.body ?? "{}")) as {
          data?: Record<string, unknown>;
        };
        row.data = { ...row.data, ...(body.data ?? {}) };
        row.version += 1;
        const result = json({ data: row.data });
        if (key) idempotency.set(key, result.clone());
        return result;
      }
      if (method === "DELETE") {
        store.delete(id);
        return json({ data: { id } });
      }
    }

    return json({ code: "not_found", error: `unhandled ${method} ${path}` }, 404);
  };

  return {
    fetchImpl,
    setDenyUpdate(value: boolean) {
      denyUpdate = value;
    },
    setForce401(value: boolean) {
      force401 = value;
    },
  };
}

export async function runAdminProviderConformance(
  factory: ConformanceFactory,
  assert: ConformanceAssert,
): Promise<void> {
  const backend = createConformanceBackend();
  let unauthorizedHits = 0;
  const harness = await factory({
    fetchImpl: backend.fetchImpl,
    baseUrl: "/api",
    onUnauthorized: () => {
      unauthorizedHits += 1;
    },
  });

  // list + offset pagination
  const page1 = await harness.list("orders", { start: 0, limit: 1 });
  assert.equal(page1.data.length, 1, "offset page size");
  assert.equal(page1.total, 2, "total count");

  // nested filters
  const filtered = await harness.list("orders", {
    filters: [{ field: "title", operator: "contains", value: "alp" }],
  });
  assert.equal(filtered.total, 1, "nested filter match");
  assert.deepEqual(
    (filtered.data[0] as { title: string }).title,
    "alpha",
    "filtered title",
  );

  // sorters
  const sorted = await harness.list("orders", {
    sorters: [{ field: "title", order: "desc" }],
  });
  assert.deepEqual(
    (sorted.data[0] as { title: string }).title,
    "beta",
    "desc sorter",
  );

  // relation expansion
  const expanded = await harness.list("orders", {
    filters: [{ field: "title", operator: "eq", value: "alpha" }],
    expand: ["customer"],
  });
  assert.ok(
    (expanded.data[0] as { customer?: { name?: string } }).customer?.name ===
      "Acme",
    "relation expand",
  );

  // CRUD
  const created = (await harness.create("orders", { title: "gamma" })) as {
    id?: string;
    data?: { id?: string };
  };
  const createdId = created.id ?? created.data?.id;
  assert.ok(createdId, "create returns id");

  const one = (await harness.getOne("orders", String(createdId))) as {
    title?: string;
    data?: { title?: string };
  };
  assert.equal(one.title ?? one.data?.title, "gamma", "getOne");

  const updated = await harness.update("orders", String(createdId), {
    title: "gamma-2",
  });
  assert.ok(updated, "update");

  await harness.deleteOne("orders", String(createdId));
  await assert.rejects(harness.getOne("orders", String(createdId)), 404);

  // deleteMany
  await harness.deleteMany("orders", ["o2"]);
  const afterDeleteMany = await harness.list("orders", {});
  assert.equal(afterDeleteMany.total, 1, "deleteMany");

  // custom action + idempotency replay
  const first = await harness.customAction("orders", "publish", {
    recordId: "o1",
    idempotencyKey: "idem-1",
  });
  const second = await harness.customAction("orders", "publish", {
    recordId: "o1",
    idempotencyKey: "idem-1",
  });
  assert.deepEqual(first, second, "idempotency replay");

  // permission denial
  backend.setDenyUpdate(true);
  assert.equal(await harness.can("orders", "update"), false, "permission denial");
  await assert.rejects(
    harness.update("orders", "o1", { title: "nope" }),
    403,
  );

  // schema projection drops inaccessible relations when deny flag toggles meta
  const metaDenied = await harness.getMeta();
  assert.equal(metaDenied.checksum, "conformance-checksum", "schema checksum");
  assert.equal(
    metaDenied.resources[0]?.relations.length ?? -1,
    0,
    "relation omitted when inaccessible",
  );
  backend.setDenyUpdate(false);

  // optimistic lock conflict
  await assert.rejects(
    harness.update(
      "orders",
      "o1",
      { title: "locked" },
      { ifMatch: "999" },
    ),
    409,
  );

  // 401 handling
  backend.setForce401(true);
  await assert.rejects(harness.list("orders", {}), 401);
  await assert.rejects(harness.list("orders", {}), 401);
  assert.equal(unauthorizedHits, 1, "401 notifies once");
  backend.setForce401(false);

  // saved views + access revalidation
  const view = await harness.createSavedView({
    resource_id: "orders",
    name: "Mine",
    columns: ["title"],
  });
  assert.ok(view.id, "saved view create");
  await harness.updateSavedView(view.id, { name: "Mine 2" });
  await assert.rejects(
    harness.createSavedView({
      resource_id: "orders",
      name: "Bad",
      columns: ["secret_note"],
    }),
    403,
  );
  await harness.deleteSavedView(view.id);
}
