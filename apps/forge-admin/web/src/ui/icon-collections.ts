import { addCollection, listIcons } from "@iconify/react";
import type { IconifyJSON } from "@iconify/types";

export type IconPrefix = "ri" | "lucide";

export const FALLBACK_BY_PREFIX: Record<IconPrefix, string> = {
  ri: "ri:folder-line",
  lucide: "lucide:circle-question-mark",
};

export const UNKNOWN_FALLBACK = "ri:error-warning-line";

let loadPromise: Promise<void> | null = null;
const loaded = new Set<IconPrefix>();

const loaders: Record<IconPrefix, () => Promise<IconifyJSON>> = {
  ri: () => import("@iconify-json/ri").then(({ icons }) => icons),
  lucide: () => import("@iconify-json/lucide").then(({ icons }) => icons),
};

export function iconPrefix(id: string | null | undefined): IconPrefix | null {
  if (!id) return null;
  const prefix = id.split(":")[0];
  if (prefix === "ri" || prefix === "lucide") return prefix;
  return null;
}

export function collectionsReady(): boolean {
  return loaded.size > 0;
}

/**
 * Load a full Iconify collection. Menu rendering should prefer the generated
 * subset (`ICON_SUBSET`) and only call this for picker / unknown custom icons.
 */
export async function ensureIconCollections(
  prefixes: IconPrefix[] = ["ri", "lucide"],
): Promise<void> {
  const missing = prefixes.filter((p) => !loaded.has(p));
  if (!missing.length) return;
  if (!loadPromise) {
    loadPromise = (async () => {
      for (const prefix of missing) {
        const data = await loaders[prefix]();
        addCollection(data);
        loaded.add(prefix);
      }
      loadPromise = null;
    })();
  }
  await loadPromise;
  const still = prefixes.filter((p) => !loaded.has(p));
  if (still.length) {
    await ensureIconCollections(still);
  }
}

export function availableIcons(prefix: IconPrefix): string[] {
  if (!loaded.has(prefix)) return [];
  return listIcons(undefined, prefix).map((id) =>
    id.startsWith(`${prefix}:`) ? id.slice(prefix.length + 1) : id,
  );
}

export function resolveMenuIconId(icon?: string | null): string {
  const prefix = iconPrefix(icon);
  if (!icon || !prefix) return UNKNOWN_FALLBACK;
  return icon;
}
