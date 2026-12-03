import type { AdminMetaDocument, AdminMetaResource } from "./meta-types";
import type { AdminApiClient } from "../http/client";

export type AdminResourceRuntime = ReturnType<typeof createAdminResourceRuntime>;

/**
 * Loads authorized Admin metadata and exposes resource projections for shells.
 */
export function createAdminResourceRuntime(client: AdminApiClient) {
  let cache: AdminMetaDocument | null = null;

  async function load(force = false): Promise<AdminMetaDocument> {
    if (!force && cache) return cache;
    cache = await client.get<AdminMetaDocument>("/admin/meta");
    return cache;
  }

  function invalidate() {
    cache = null;
  }

  async function listResources(): Promise<AdminMetaResource[]> {
    const doc = await load();
    return doc.resources;
  }

  async function getResource(id: string): Promise<AdminMetaResource | undefined> {
    const doc = await load();
    return doc.resources.find((r) => r.id === id);
  }

  return { load, invalidate, listResources, getResource };
}
