import type { PageMeta } from "@/core/page-meta";

/** Page contract for the registry; the component itself stays in page.tsx. */
const meta = {
  key: "monitor.login_logs",
  archetype: "table",
  load: () => import("./page"),
} satisfies PageMeta;

export default meta;
