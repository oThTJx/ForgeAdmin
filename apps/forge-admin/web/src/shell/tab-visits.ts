/**
 * Tracks which keep-alive tab panes have been activated at least once.
 * Inactive panes that were never opened stay unmounted so a restored tab list
 * does not fire every page's data requests on boot.
 */
export type TabVisits = Set<string>;

export function addVisit(visited: TabVisits, path: string): TabVisits {
  if (visited.has(path)) return visited;
  const next = new Set(visited);
  next.add(path);
  return next;
}

export function pruneVisits(visited: TabVisits, openPaths: readonly string[]): TabVisits {
  const open = new Set(openPaths);
  for (const path of visited) {
    if (!open.has(path)) {
      return new Set([...visited].filter((candidate) => open.has(candidate)));
    }
  }
  return visited;
}

export function isPaneMounted(visited: TabVisits, path: string, active: string): boolean {
  return path === active || visited.has(path);
}
