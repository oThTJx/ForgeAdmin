/**
 * Schema artifact identity for the shell manifest.
 *
 * Kept separate from `@/spec` so runtime shell code can read the checksum
 * without pulling the generated resource type map / validators into the same
 * eager graph.
 */
export {
  ADMIN_SCHEMA_CHECKSUM,
  ADMIN_SCHEMA_SHA256,
  ADMIN_SCHEMA_VERSION,
} from "./generated";
