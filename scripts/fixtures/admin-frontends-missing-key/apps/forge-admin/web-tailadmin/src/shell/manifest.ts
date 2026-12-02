import { ADMIN_SCHEMA_CHECKSUM } from "@forge/admin-spec";
export type ShellManifest = { name: string; schemaChecksum: string; componentKeys: ReadonlySet<string> };
export const shellManifest: ShellManifest = {
  name: "forge-admin-web-tailadmin",
  schemaChecksum: ADMIN_SCHEMA_CHECKSUM,
  componentKeys: new Set(["dashboard"]),
};
