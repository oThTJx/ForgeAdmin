import type { ComponentType } from "react";

/**
 * The shape every page module declares about itself.
 *
 * `PageMeta` is deliberately thin and lives in core so the registry, the
 * skeleton and the archetype table can all name a page without importing its
 * component. Pages move here from hand-written tables: `PAGE_ARCHETYPES` is the
 * remaining copy until Task 20 replaces it with `meta.archetype`.
 */
export type PageArchetype = "dashboard" | "table" | "form" | "settings" | "chat";

export type PageMeta = {
  /** Registry key, e.g. `system.users`. */
  key: string;
  archetype: PageArchetype;
  load: () => Promise<{ default: ComponentType }>;
};

export const PAGE_ARCHETYPE_VALUES: readonly PageArchetype[] = [
  "dashboard",
  "table",
  "form",
  "settings",
  "chat",
];