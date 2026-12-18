import type { PageMeta } from "@/core/page-meta";

/** Page contract for the registry; the component itself stays in page.tsx. */
const meta = {
  key: "system.infra.messaging_business",
  archetype: "settings",
  load: () => import("./page"),
} satisfies PageMeta;

export default meta;
