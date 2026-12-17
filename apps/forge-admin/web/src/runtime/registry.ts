import type { ComponentType } from "react";

import type { PageMeta } from "@/core/page-meta";
import { BUNDLED_PAGES } from "@/spec/bundled-pages";
import { createLazyPage, type LazyPage } from "@/runtime/lazy-page";
import { installRegistry } from "@/runtime/registry-handle";

/**
 * The registry: every page meta from the build-time bundled-pages list,
 * filtered by the keys that list activates.
 *
 * Adding a page is still a directory under src/modules/ plus regenerating
 * the bundled-pages inventory (Task 5). Runtime no longer walks the tree
 * with import.meta.glob — only metas listed in BUNDLED_PAGES enter the
 * dependency graph, so inactive page chunks stay out of the bundle.
 *
 * Responsibilities:
 *   - which keys/metas are bundled -> src/spec/bundled-pages.ts
 *   - which module backs a key -> the directory tree under src/modules/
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

const discovered = Object.fromEntries(
  Object.entries(BUNDLED_PAGES).map(([key, meta]) => [key, { default: meta }]),
);
export const { declared, pages } = buildPages(discovered, Object.keys(BUNDLED_PAGES));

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
