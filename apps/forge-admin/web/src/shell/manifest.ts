import { ADMIN_SCHEMA_CHECKSUM } from "@forge/admin-spec";
import { componentRegistry } from "../plugins/registry";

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
