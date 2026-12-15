import type { PageMeta } from "@/core/page-meta";

/**
 * Read-only application / hosted-module catalog (ADR-030 §4). Facts come from the
 * boot catalog; enabling stays a Profile / Bundle / Cargo feature operation.
 */
const meta = {
  key: "system.apps",
  archetype: "settings",
  load: () => import("./page"),
} satisfies PageMeta;

export default meta;
