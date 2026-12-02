import { ADMIN_SCHEMA_CHECKSUM } from "@forge/admin-spec";
import { KNOWN_KEYS } from "../lib/keys";

export type ShellManifest = {
  name: string;
  schemaChecksum: string;
  componentKeys: ReadonlySet<string>;
};

export const shellManifest: ShellManifest = {
  name: "forge-admin-web-tailadmin",
  schemaChecksum: ADMIN_SCHEMA_CHECKSUM,
  componentKeys: KNOWN_KEYS,
};
