import type { PageMeta } from "@/core/page-meta";

const meta = {
  key: "system.products",
  archetype: "table",
  load: () => import("./page"),
} satisfies PageMeta;

export default meta;
