import { RESOURCE_IDS, RESOURCES } from "@forge/admin-spec";

/** Static capability snapshot derived from the committed Admin schema. */
export function listSchemaResourceIds(): readonly string[] {
  return RESOURCE_IDS;
}

export function schemaResource(id: string) {
  return (RESOURCES as Record<string, (typeof RESOURCES)[keyof typeof RESOURCES]>)[id];
}
