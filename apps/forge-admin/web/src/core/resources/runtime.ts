import type { AdminMetaDocument, AdminMetaResource } from "@/core/resources/meta-types";
import type { AdminApiClient } from "@/core/http/client";
import {
  compareSchemaChecksum,
  type SchemaDriftStatus,
} from "@/core/resources/schema-drift";

export type { SchemaDriftStatus } from "@/core/resources/schema-drift";
export { compareSchemaChecksum } from "@/core/resources/schema-drift";

export type AdminResourceRuntime = ReturnType<typeof createAdminResourceRuntime>;

/**
 * Boot-time drift check: fetch `/admin/meta` and compare to the committed shell
 * artifact checksum (`ADMIN_SCHEMA_CHECKSUM` / `shellManifest.schemaChecksum`).
 */
/** Prefer artifact checksum; fall back to projected checksum for older servers. */
export function metaArtifactChecksum(doc: AdminMetaDocument): string {
  const artifact = doc.artifact_checksum?.trim();
  if (artifact) return artifact;
  return doc.checksum;
}

export async function checkRuntimeSchemaDrift(
  client: Pick<AdminApiClient, "get">,
  expectedChecksum: string,
): Promise<SchemaDriftStatus> {
  try {
    const doc = await client.get<AdminMetaDocument>("/admin/meta");
    return compareSchemaChecksum(expectedChecksum, metaArtifactChecksum(doc));
  } catch (e) {
    return {
      matched: false,
      expected: expectedChecksum,
      actual: null,
      error: e instanceof Error ? e.message : String(e),
    };
  }
}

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

  async function checkDrift(expectedChecksum: string): Promise<SchemaDriftStatus> {
    const doc = await load();
    return compareSchemaChecksum(expectedChecksum, metaArtifactChecksum(doc));
  }

  return { load, invalidate, listResources, getResource, checkDrift };
}
