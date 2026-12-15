import type { PageMeta } from "@/core/page-meta";

const meta = {
  key: "settings.general",
  archetype: "settings",
  load: () => import("./page"),
} satisfies PageMeta;

export default meta;
