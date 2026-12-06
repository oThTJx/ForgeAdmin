import { ADMIN_SCHEMA_CHECKSUM } from "@/spec";
import { componentRegistry } from "../registry";
import {
  compareSchemaChecksum,
  type SchemaDriftStatus,
} from "../admin/resources/schema-drift";

export type ShellManifest = {
  name: string;
  schemaChecksum: string;
  componentKeys: ReadonlySet<string>;
};

export const shellManifest: ShellManifest = {
  name: "forge-admin-web",
  schemaChecksum: ADMIN_SCHEMA_CHECKSUM,
  componentKeys: new Set(Object.keys(componentRegistry)),
};

/** Compare a live `/admin/meta` checksum to this shell's committed artifact. */
export function matchSchemaChecksum(
  actual: string | null | undefined,
): SchemaDriftStatus {
  return compareSchemaChecksum(shellManifest.schemaChecksum, actual);
}
