import type { PageMeta } from "@/core/page-meta";

const meta = {
  key: "settings.deployment",
  archetype: "settings",
  load: () => import("./page"),
} satisfies PageMeta;

export default meta;
