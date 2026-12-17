import { describe, expect, it, vi } from "vitest";
import { createAdminApiClient, type AdminApiClient } from "@/core/http/client";
import { AdminApiError } from "@/core/http/errors";
import { checkRuntimeSchemaDrift, compareSchemaChecksum } from "@/core/resources/runtime";
import { matchSchemaChecksum, shellManifest } from "@/runtime/manifest";

type MetaGet = Pick<AdminApiClient, "get">;

function metaClient(payload: unknown): MetaGet {
  return {
    get: (async <T>(_path: string): Promise<T> => payload as T) as MetaGet["get"],
  };
}

function failingMetaClient(err: Error): MetaGet {
  return {
    get: (async <T>(_path: string): Promise<T> => {
      throw err;
    }) as MetaGet["get"],
  };
}

describe("schema drift compare", () => {
  it("matches equal checksums", () => {
    const status = compareSchemaChecksum("abc", "abc");
    expect(status.matched).toBe(true);
    expect(status.expected).toBe("abc");
    expect(status.actual).toBe("abc");
  });

  it("reports mismatch", () => {
    const status = compareSchemaChecksum("abc", "xyz");
    expect(status.matched).toBe(false);
    expect(status.actual).toBe("xyz");
  });

  it("treats missing actual as drift", () => {
    expect(compareSchemaChecksum("abc", null).matched).toBe(false);
    expect(compareSchemaChecksum("abc", "").error).toBe("missing checksum");
  });

  it("shellManifest.matchSchemaChecksum uses committed artifact", () => {
    const ok = matchSchemaChecksum(shellManifest.schemaChecksum);
    expect(ok.matched).toBe(true);
    const bad = matchSchemaChecksum("deadbeef");
    expect(bad.matched).toBe(false);
    expect(bad.expected).toBe(shellManifest.schemaChecksum);
  });
});

describe("checkRuntimeSchemaDrift", () => {
  it("returns matched when /admin/meta artifact_checksum agrees", async () => {
    const client = metaClient({
      schema_version: 1,
      checksum: "projected-different",
      artifact_checksum: "same",
      resources: [],
    });
    const spy = vi.spyOn(client, "get");
    const status = await checkRuntimeSchemaDrift(client, "same");
    expect(status.matched).toBe(true);
    expect(spy).toHaveBeenCalledWith("/admin/meta");
  });

  it("falls back to projected checksum when artifact_checksum absent", async () => {
    const status = await checkRuntimeSchemaDrift(
      metaClient({
        schema_version: 1,
        checksum: "projected-only",
        resources: [],
      }),
      "projected-only",
    );
    expect(status.matched).toBe(true);
  });

  it("returns mismatch when server artifact checksum differs", async () => {
    const status = await checkRuntimeSchemaDrift(
      metaClient({
        schema_version: 1,
        checksum: "projected",
        artifact_checksum: "server",
        resources: [],
      }),
      "client",
    );
    expect(status.matched).toBe(false);
    expect(status.expected).toBe("client");
    expect(status.actual).toBe("server");
  });

  it("surfaces fetch errors as drift with error text", async () => {
    const status = await checkRuntimeSchemaDrift(
      failingMetaClient(new Error("network down")),
      "client",
    );
    expect(status.matched).toBe(false);
    expect(status.error).toContain("network down");
  });
});

describe("mutation guard on AdminApiClient", () => {
  it("allows writes when guard is clear", async () => {
    const fetchImpl = vi.fn(async () =>
      new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { "content-type": "application/json" },
      }),
    );
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    await client.post("/admin/x", { a: 1 });
    expect(fetchImpl).toHaveBeenCalled();
  });

  it("blocks mutating verbs when schema drift guard is set", async () => {
    const fetchImpl = vi.fn(async () =>
      new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { "content-type": "application/json" },
      }),
    );
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    client.setMutationGuard("schema drifted");
    await expect(client.post("/admin/x", {})).rejects.toMatchObject({
      code: "schema_drift",
      status: 409,
    });
    await expect(client.put("/admin/x", {})).rejects.toBeInstanceOf(AdminApiError);
    await expect(client.patch("/admin/x", {})).rejects.toBeInstanceOf(AdminApiError);
    await expect(client.del("/admin/x")).rejects.toBeInstanceOf(AdminApiError);
    expect(fetchImpl).not.toHaveBeenCalled();
    // Reads still work.
    await client.get("/admin/meta");
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    client.setMutationGuard(null);
    await client.post("/admin/x", {});
    expect(fetchImpl).toHaveBeenCalledTimes(2);
  });
});
