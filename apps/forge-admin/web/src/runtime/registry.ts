import type { ComponentType } from "react";

import type { PageMeta } from "@/core/page-meta";
import { ACTIVE_COMPONENT_KEYS } from "@/spec/active-keys";
import { createLazyPage, type LazyPage } from "@/runtime/lazy-page";
import { installRegistry } from "@/runtime/registry-handle";

/**
 * The registry: every page module discovered from the file system, filtered by
 * the keys the current schema activates.
 *
 * This file used to be generated. Splitting the two responsibilities is what
 * makes adding a page a directory instead of a table edit:
 *   - which keys are active  -> src/spec/active-keys.ts (from admin-schema.json)
 *   - which module backs a key -> the directory tree under src/modules/
 *
 * `import.meta.glob` is eager only for `meta.ts`, which carries the key, the
 * archetype and a loader. The page chunk itself stays lazy.
 */
export type DiscoveredPages = Record<string, { default: PageMeta }>;

export function buildPages(
  discovered: DiscoveredPages,
  active: readonly string[],
): { declared: Map<string, PageMeta>; pages: Map<string, PageMeta> } {
  const declared = new Map<string, PageMeta>();
  for (const mod of Object.values(discovered)) {
    const meta = mod?.default;
    if (meta && typeof meta.key === "string" && meta.key) {
      declared.set(meta.key, meta);
    }
  }

  const pages = new Map<string, PageMeta>();
  for (const key of active) {
    const meta = declared.get(key);
    if (meta) pages.set(key, meta);
  }

  return { declared, pages };
}

const discovered = import.meta.glob<{ default: PageMeta }>("../modules/**/meta.ts", {
  eager: true,
});

export const { declared, pages } = buildPages(discovered, ACTIVE_COMPONENT_KEYS);

const lazyPages = new Map<string, LazyPage>();
for (const [key, meta] of pages) {
  lazyPages.set(
    key,
    createLazyPage(() => meta.load().then((module) => module.default)),
  );
}

export const componentRegistry: Record<string, ComponentType> = {};
export const componentPreloaders: Record<string, () => Promise<void>> = {};

for (const [key, page] of lazyPages) {
  componentRegistry[key] = page.Component;
  componentPreloaders[key] = page.preload;
}

// Hand the tables to the runtime so menu state, prefetch and the shell manifest
// can query them without importing this file (which pulls in every page).
installRegistry({ registry: componentRegistry, preloaders: componentPreloaders });