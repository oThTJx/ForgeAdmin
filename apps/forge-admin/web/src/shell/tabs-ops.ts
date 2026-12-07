/** Pure tab list helpers — kept free of React for unit tests. */

export type TabLike = {
  path: string;
  closable: boolean;
};

/**
 * Include the current route in the render list before the provider effect has
 * copied it into persisted tab state. The route is the source of truth for what
 * the content outlet shows; the tab list must never lag it by a render.
 */
export function withActiveTab<T extends TabLike>(
  tabs: T[],
  active: T | null | undefined,
  home: T,
): T[] {
  if (!active) return tabs;
  if (tabs.some((tab) => tab.path === active.path)) return tabs;

  const base =
    tabs.length === 0
      ? [home]
      : tabs.some((tab) => tab.path === home.path)
        ? tabs
        : [home, ...tabs];
  return base.some((tab) => tab.path === active.path) ? base : [...base, active];
}

/** Remove open tabs the current menu no longer permits; affix tabs stay. */
export function retainAllowedTabs<T extends TabLike>(
  tabs: T[],
  allowedPaths: readonly string[],
): T[] {
  const allowed = new Set(allowedPaths);
  const next = tabs.filter((tab) => !tab.closable || allowed.has(tab.path));
  return next.length === tabs.length ? tabs : next;
}

/** Pick the next active tab after removing `closedPath` at `closedIndex`. */
export function tabPathAfterClose<T extends TabLike>(
  remaining: T[],
  closedIndex: number,
): string | undefined {
  if (!remaining.length) return undefined;
  const index = Math.min(Math.max(closedIndex, 0), remaining.length - 1);
  return remaining[index]?.path;
}

export function closeTabsLeft<T extends TabLike>(tabs: T[], path: string): T[] {
  const index = tabs.findIndex((tab) => tab.path === path);
  if (index <= 0) return tabs;
  return tabs.filter((tab, i) => i >= index || !tab.closable);
}

export function closeTabsRight<T extends TabLike>(tabs: T[], path: string): T[] {
  const index = tabs.findIndex((tab) => tab.path === path);
  if (index < 0) return tabs;
  return tabs.filter((tab, i) => i <= index || !tab.closable);
}

export function reorderTabList<T extends TabLike>(
  tabs: T[],
  activePath: string,
  overPath: string,
): T[] {
  if (activePath === overPath) return tabs;
  const from = tabs.findIndex((tab) => tab.path === activePath);
  const to = tabs.findIndex((tab) => tab.path === overPath);
  if (from < 0 || to < 0) return tabs;
  const moving = tabs[from];
  if (!moving.closable) return tabs;
  const next = [...tabs];
  next.splice(from, 1);
  let insertAt = to;
  if (!next[0]?.closable && insertAt === 0) insertAt = 1;
  next.splice(insertAt, 0, moving);
  return next;
}
