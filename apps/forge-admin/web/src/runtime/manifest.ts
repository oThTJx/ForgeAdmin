import { ADMIN_SCHEMA_CHECKSUM } from "@/spec/checksum";
import { registeredComponentKeys } from "@/runtime/registry-handle";
import {
  compareSchemaChecksum,
  type SchemaDriftStatus,
} from "@/core/resources/schema-drift";

export type ShellManifest = {
  name: string;
  schemaChecksum: string;
  componentKeys: ReadonlySet<string>;
};

export const shellManifest: ShellManifest = {
  name: "forge-admin-web",
  schemaChecksum: ADMIN_SCHEMA_CHECKSUM,
  /** Read through the registry handle; the registry itself imports every page. */
  get componentKeys() {
    return new Set(registeredComponentKeys());
  },
};

/** Compare a live `/admin/meta` checksum to this shell's committed artifact. */
export function matchSchemaChecksum(
  actual: string | null | undefined,
): SchemaDriftStatus {
  return compareSchemaChecksum(shellManifest.schemaChecksum, actual);
}
