import type { PageMeta } from "@/core/page-meta";

/** Page contract for the registry; the component itself stays in page.tsx. */
const meta = {
  key: "system.infra.payment.operations",
  archetype: "settings",
  load: () => import("./page"),
} satisfies PageMeta;

export default meta;
