import type { PageMeta } from "@/core/page-meta";

const meta = {
  key: "content.cms",
  archetype: "table",
  load: () => import("./page"),
} satisfies PageMeta;

export default meta;
