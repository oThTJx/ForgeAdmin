/**
 * Tracks which keep-alive tab panes have been activated, in LRU order
 * (oldest first, most recent last). Inactive panes that were never opened
 * stay unmounted so a restored tab list does not fire every page's data
 * requests on boot.
 */

/** Soft cap for simultaneously mounted keep-alive panes / open closable tabs. */
export const MAX_OPEN_TABS = 12;

export type TabVisits = readonly string[];

export function addVisit(visited: TabVisits, path: string): TabVisits {
  if (visited[visited.length - 1] === path) return visited;
  return [...visited.filter((candidate) => candidate !== path), path];
}

export function pruneVisits(
  visited: TabVisits,
  openPaths: readonly string[],
): TabVisits {
  const open = new Set(openPaths);
  const next = visited.filter((path) => open.has(path));
  return next.length === visited.length ? visited : next;
}

export function isPaneMounted(
  visited: TabVisits,
  path: string,
  active: string,
): boolean {
  return path === active || visited.includes(path);
}

/** Most recently activated paths (includes `active`), newest last, capped at `k`. */
export function mostRecent(
  visited: TabVisits,
  active: string,
  k: number,
): ReadonlySet<string> {
  if (k <= 0) return new Set();
  const ordered = visited.includes(active) ? [...visited] : [...visited, active];
  return new Set(ordered.slice(Math.max(0, ordered.length - k)));
}

type EvictableTab = { path: string; closable: boolean };

/**
 * Drop least-recently-activated closable tabs until `tabs.length <= max`.
 * Non-closable tabs and the active path are never removed.
 */
export function evictLeastRecentTabs<T extends EvictableTab>(
  tabs: T[],
  visitOrder: readonly string[],
  active: string,
  max: number = MAX_OPEN_TABS,
): T[] {
  if (tabs.length <= max) return tabs;
  let next = tabs;
  while (next.length > max) {
    const candidates = next.filter(
      (tab) => tab.closable && tab.path !== active,
    );
    if (!candidates.length) break;
    candidates.sort((left, right) => {
      const leftIdx = visitOrder.indexOf(left.path);
      const rightIdx = visitOrder.indexOf(right.path);
      // Never visited sorts as oldest (-1).
      return leftIdx - rightIdx;
    });
    const victim = candidates[0]!.path;
    next = next.filter((tab) => tab.path !== victim);
  }
  return next;
}
